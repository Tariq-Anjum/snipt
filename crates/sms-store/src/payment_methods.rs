use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, params};
use sms_types::ParsedSms;
use sms_types::payment_methods::{AccountKind, PaymentMethodDetails, PaymentMethodOverride};

use crate::query::{PARSED_COLS, RAW_COLS, parsed_from_row};
use crate::{Result, Store, StoreError, write_tx};

type Overrides = BTreeMap<String, PaymentMethodOverride>;
const KEY: &str = "finance.paymentMethodOverrides";

fn payment_alerts(conn: &Connection) -> Result<Vec<ParsedSms>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {RAW_COLS}, {PARSED_COLS} FROM messages
         WHERE is_outgoing = 0 AND otp_json IS NULL AND is_known_contact = 0
           AND thread_id IN (SELECT thread_id FROM threads WHERE is_blocked = 0)
           AND thread_id NOT IN (SELECT thread_id FROM vault_threads)
           AND (txn_json IS NOT NULL OR lower(body) LIKE '%bal%' OR lower(body) LIKE '%lmt%'
                OR lower(body) LIKE '%limit%' OR lower(body) LIKE '%card%'
                OR lower(body) LIKE '%wallet%' OR lower(body) LIKE '%a/c%')
         ORDER BY ins_seq"
    ))?;
    Ok(stmt
        .query_map([], parsed_from_row)?
        .collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn read_overrides(conn: &Connection) -> Result<Overrides> {
    let value: Option<String> = conn
        .prepare_cached("SELECT json FROM settings WHERE key = ?1")?
        .query_row([KEY], |row| row.get(0))
        .optional()?;
    Ok(value
        .map(|value| serde_json::from_str(&value))
        .transpose()?
        .unwrap_or_default())
}

fn write_overrides(conn: &Connection, records: &Overrides) -> Result<()> {
    conn.execute(
        "INSERT INTO settings(key,json) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET json=excluded.json",
        params![KEY, serde_json::to_string(records)?],
    )?;
    Ok(())
}

fn validate_override(value: &PaymentMethodOverride) -> Result<()> {
    if value
        .statement_day
        .into_iter()
        .chain(value.due_day)
        .any(|day| !(1..=31).contains(&day))
        || value
            .available_credit_limit
            .is_some_and(|amount| !amount.is_finite())
        || value
            .total_credit_limit
            .is_some_and(|amount| !amount.is_finite() || amount < 0.0)
    {
        return Err(StoreError::Invalid(
            "invalid card billing day or credit limit",
        ));
    }
    Ok(())
}

pub(crate) fn merge_overrides(conn: &Connection, from: &Overrides) -> Result<()> {
    if from.is_empty() {
        return Ok(());
    }
    let mut records = read_overrides(conn)?;
    for (id, value) in from {
        validate_override(value)?;
        records.entry(id.clone()).or_insert_with(|| value.clone());
    }
    write_overrides(conn, &records)
}

impl Store {
    pub fn payment_methods(&self) -> Result<Vec<PaymentMethodDetails>> {
        let alerts = payment_alerts(&self.conn)?;
        Ok(sms_engine::payment_methods::payment_methods(
            &alerts,
            &read_overrides(&self.conn)?,
        ))
    }

    pub fn set_payment_method_override(
        &mut self,
        id: &str,
        value: Option<PaymentMethodOverride>,
    ) -> Result<()> {
        let tx = write_tx(&mut self.conn)?;
        let alerts = payment_alerts(&tx)?;
        let methods = sms_engine::payment_methods::payment_methods(&alerts, &Overrides::new());
        let card = methods
            .iter()
            .find(|m| m.kind == AccountKind::CreditCard && m.id == id)
            .ok_or(StoreError::Invalid("unknown credit card"))?;
        let mut records = read_overrides(&tx)?;
        records.remove(id);
        if let Some(last4) = card
            .last_digits
            .as_deref()
            .filter(|digits| digits.len() == 4)
        {
            let last3 = &last4[1..];
            let matches = methods
                .iter()
                .filter(|method| {
                    method.bank == card.bank
                        && method.kind == card.kind
                        && method
                            .last_digits
                            .as_deref()
                            .is_some_and(|digits| digits.len() == 4 && digits.ends_with(last3))
                })
                .count();
            if matches == 1 {
                let old = serde_json::to_string(&(&card.bank, card.kind, Some(last3)))?;
                records.remove(&old);
            }
        }
        if let Some(value) = value {
            validate_override(&value)?;
            records.insert(id.to_owned(), value);
        }
        write_overrides(&tx, &records)?;
        tx.commit()?;
        Ok(())
    }
}
