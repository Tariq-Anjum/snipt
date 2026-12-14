//! Ingest: classify (sms-engine) + insert + incremental thread recompute.

use std::collections::BTreeSet;

use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use sms_engine::{Analysis, budget::categorize_merchant_expense};
use sms_types::{MessageProtocol, RawSms, js, time::is_valid_timestamp_ms};

use crate::ids::{IdKind, MAX_EXTERNAL_ID, allocate, note_used, valid_id};
use crate::{Result, Store, StoreError, threads::recompute_thread, vault};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct IngestReport {
    pub inserted: usize,
    pub skipped_existing: usize,
    pub threads_touched: usize,
}

/// Input of store.ts `ingestIncomingSms`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct IncomingSms {
    pub sender: String,
    #[serde(default)]
    pub contact_name: Option<String>,
    pub body: String,
    pub is_known_contact: bool,
    pub sim_slot: u8,
    #[serde(default)]
    pub protocol: Option<MessageProtocol>,
    #[serde(default)]
    pub timestamp_ms: Option<i64>,
}

pub(crate) fn enum_str<T: Serialize>(v: &T) -> String {
    match serde_json::to_value(v) {
        Ok(serde_json::Value::String(s)) => s,
        _ => unreachable!("enum serialises to a string"),
    }
}

/// Non-body parts of the TS search haystack for one message.
pub(crate) fn search_extra(a: &Analysis) -> String {
    let txn = a.transaction.as_ref();
    [
        a.otp.as_ref().map_or("", |o| o.code.as_str()),
        txn.and_then(|t| t.merchant_or_vpa.as_deref()).unwrap_or(""),
        txn.map_or("", |t| t.payment_method.as_str()),
        txn.and_then(|t| t.reference_id.as_deref()).unwrap_or(""),
        a.reminder
            .as_ref()
            .and_then(|r| r.reference.as_deref())
            .unwrap_or(""),
    ]
    .join(" ")
}

fn opt_json<T: Serialize>(v: &Option<T>) -> Result<Option<String>> {
    Ok(match v {
        Some(x) => Some(serde_json::to_string(x)?),
        None => None,
    })
}

/// Insert one analysed message. Returns false when the id already exists.
pub(crate) fn insert_message(tx: &Transaction<'_>, sms: &RawSms, a: &Analysis) -> Result<bool> {
    if sms.sim_slot > 1 {
        return Err(StoreError::Invalid("simSlot must be 0 or 1"));
    }
    if !is_valid_timestamp_ms(sms.timestamp_ms) {
        return Err(StoreError::Invalid("timestampMs out of range"));
    }
    if !valid_id(sms.id) || !valid_id(sms.thread_id) {
        return Err(StoreError::Invalid("id out of range"));
    }
    let exists: Option<i64> = tx
        .prepare_cached("SELECT 1 FROM messages WHERE id = ?1")?
        .query_row([sms.id], |r| r.get(0))
        .optional()?;
    if exists.is_some() {
        return Ok(false);
    }
    let public = vault::write_public(tx, sms.thread_id)?;
    insert_analyzed(tx, sms, a, public.as_ref(), None)
}

/// The restore path hands in existing ciphertext so a stub is never re-encrypted.
pub(crate) fn insert_analyzed(
    tx: &Transaction<'_>,
    sms: &RawSms,
    a: &Analysis,
    public: Option<&sms_crypto::message_vault::Key>,
    restored: Option<&sms_crypto::message_vault::VaultMessage>,
) -> Result<bool> {
    let record = match (public, restored) {
        (_, Some(v)) => Some(serde_json::to_string(&v.record)?),
        (Some(public), None) => Some(vault::record(tx, sms, None, public, None, &vault::Content::new(sms, a))?),
        (None, None) => None,
    };
    let clear = record.is_none();
    let txn = match restored {
        Some(v) => v.finance.clone(),
        None if !clear => a.transaction.as_ref().map(vault::finance_only),
        None => a.transaction.clone(),
    };
    let c = &a.classification;
    let seq: i64 = tx.query_row("SELECT COALESCE(MAX(ins_seq), 0) + 1 FROM messages", [], |r| r.get(0))?;
    tx.prepare_cached(
        "INSERT INTO messages (id, ins_seq, thread_id, sender, sender_lc, contact_name, body, ts_ms,
            is_known_contact, is_outgoing, sim_slot, is_read, is_starred, protocol, rcs_status,
            rcs_card_json, category, confidence, reason, scores_json, sender_kind_json, otp_json,
            txn_json, reminder_json, search_extra, vault_record, vault_origin_msg, vault_origin_thread, vault_trades)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18,
            ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29)",
    )?
    .execute(params![
        sms.id,
        seq,
        sms.thread_id,
        sms.sender,
        sms.sender.to_lowercase(),
        sms.contact_name,
        if clear { &sms.body } else { "" },
        sms.timestamp_ms,
        sms.is_known_contact,
        sms.is_outgoing,
        sms.sim_slot,
        sms.is_read,
        sms.is_starred,
        sms.protocol.as_ref().map(enum_str),
        sms.rcs_status.as_ref().map(enum_str),
        clear.then(|| opt_json(&sms.rcs_rich_card)).transpose()?.flatten(),
        c.category.as_str(),
        c.confidence,
        enum_str(&c.reason),
        serde_json::to_string(&c.scores)?,
        serde_json::to_string(&a.sender_kind)?,
        clear.then(|| opt_json(&a.otp)).transpose()?.flatten(),
        opt_json(&txn)?,
        clear.then(|| opt_json(&a.reminder)).transpose()?.flatten(),
        if clear { search_extra(a) } else { String::new() },
        record,
        restored.map(|v| v.record.message_id).filter(|id| *id != sms.id),
        restored.map(|v| v.record.thread_id).filter(|id| *id != sms.thread_id),
        restored.and_then(|v| v.trades.as_ref()).map(serde_json::to_string).transpose()?,
    ])?;
    insert_transaction(tx, sms, txn.as_ref(), clear)?;
    if restored.is_none() {
        vault::ingest_trade(tx, sms, a, public)?;
    }
    note_used(tx, IdKind::Message, sms.id)?;
    note_used(tx, IdKind::Thread, sms.thread_id)?;
    Ok(true)
}

fn insert_transaction(
    tx: &Transaction<'_>, sms: &RawSms, txn: Option<&sms_types::ExtractedTransaction>, clear: bool,
) -> Result<()> {
    if let Some(t) = txn {
        tx.prepare_cached(
            "INSERT INTO transactions (msg_id, ts_ms, amount, direction, method, last4, merchant,
                ref_id, balance, budget_category)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        )?
        .execute(params![
            sms.id,
            if clear { sms.timestamp_ms } else { vault::day_bucket(sms.timestamp_ms) },
            t.amount,
            enum_str(&t.direction),
            if clear { t.payment_method.as_str() } else { "" },
            t.account_last4,
            t.merchant_or_vpa,
            t.reference_id,
            t.available_balance,
            if clear { categorize_merchant_expense(t.merchant_or_vpa.as_deref(), &sms.body).as_str() } else { "Other" },
        ])?;
    }
    Ok(())
}

impl Store {
    /// Classify and insert a batch in one transaction; threads touched are
    /// recomputed once each. Existing ids are skipped (idempotent re-import).
    /// Explicit ids (dev seed, tests) must lie in `1..=MAX_EXTERNAL_ID`, so
    /// they can never exhaust the allocator (R4 #2); a batch with any other
    /// id changes nothing.
    pub fn ingest_batch(&mut self, messages: &[RawSms]) -> Result<IngestReport> {
        if messages
            .iter()
            .any(|m| m.id > MAX_EXTERNAL_ID || m.thread_id > MAX_EXTERNAL_ID)
        {
            return Err(StoreError::Invalid("id above the external id range"));
        }
        let tx = crate::write_tx(&mut self.conn)?;
        let mut report = IngestReport::default();
        let mut touched = BTreeSet::new();
        for sms in messages {
            let a = self.engine.analyze(sms);
            if insert_message(&tx, sms, &a)? {
                report.inserted += 1;
                touched.insert(sms.thread_id);
            } else {
                report.skipped_existing += 1;
            }
        }
        for t in &touched {
            recompute_thread(&tx, *t)?;
        }
        report.threads_touched = touched.len();
        tx.commit()?;
        Ok(report)
    }

    /// Port of store.ts `ingestIncomingSms`: assigns id / thread id, un-archives
    /// the thread, classifies, stores. `now_ms` is used when no timestamp given.
    pub fn ingest_incoming(&mut self, input: &IncomingSms, now_ms: i64) -> Result<RawSms> {
        Ok(self.ingest_from_provider(input, None, now_ms)?.0)
    }

    /// [`Store::ingest_incoming`] for a message that also exists in the
    /// platform provider (Android `content://sms` `_id`). A provider id that is
    /// already stored is not ingested again: the stored message is returned
    /// with `false`, so receiver retries and re-syncs are idempotent.
    pub fn ingest_from_provider(
        &mut self,
        input: &IncomingSms,
        provider_id: Option<i64>,
        now_ms: i64,
    ) -> Result<(RawSms, bool)> {
        self.ingest_with_receipt(input, provider_id, now_ms, |_, _, _| Ok(()))
    }

    /// Persist platform receipt metadata in the message's write transaction.
    pub fn ingest_with_receipt(
        &mut self,
        input: &IncomingSms,
        provider_id: Option<i64>,
        now_ms: i64,
        receipt: impl FnOnce(&Transaction<'_>, &RawSms, bool) -> rusqlite::Result<()>,
    ) -> Result<(RawSms, bool)> {
        let link = match provider_id {
            Some(p) => ProviderLink::Sms(p),
            None => ProviderLink::None,
        };
        let tx = crate::write_tx(&mut self.conn)?;
        let r = ingest_in_tx(&tx, &self.engine, input, link, now_ms)?;
        receipt(&tx, &r.0, r.1)?;
        tx.commit()?;
        Ok(r)
    }
}

impl Store {
    /// Replay / import of an existing provider row (R5 #4): the tombstone
    /// check runs inside the same write transaction as the insert, so a row
    /// deleted locally between the reconcile query and this call is never
    /// resurrected. Returns `None` for a tombstoned provider id. Live
    /// receipts use [`Store::ingest_from_provider`] (a fresh provider row
    /// whose id the provider may have reused is never refused there).
    pub fn ingest_replayed(
        &mut self,
        input: &IncomingSms,
        provider_id: i64,
        now_ms: i64,
    ) -> Result<Option<(RawSms, bool)>> {
        let tx = crate::write_tx(&mut self.conn)?;
        let tombstoned = tx
            .prepare_cached("SELECT 1 FROM provider_tombstones WHERE provider_id = ?1")?
            .exists([provider_id])?;
        if tombstoned {
            return Ok(None);
        }
        let r = ingest_in_tx(
            &tx,
            &self.engine,
            input,
            ProviderLink::Sms(provider_id),
            now_ms,
        )?;
        tx.commit()?;
        Ok(Some(r))
    }
}

/// Which Telephony provider row (if any) a received message mirrors. SMS and
/// MMS provider ids are separate namespaces (`content://sms` vs
/// `content://mms` `_id`), stored in separate columns (`provider_id`,
/// `mms_id`), so an SMS id can never match an MMS row or vice versa.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProviderLink {
    None,
    Sms(i64),
    Mms(i64),
}

/// Shared receive path (store.ts `ingestIncomingSms` + provider idempotence)
/// inside the caller's write transaction. A provider id that is already
/// stored returns the stored message with `false`.
pub(crate) fn ingest_in_tx(
    tx: &Transaction<'_>,
    engine: &sms_engine::SmsEngine,
    input: &IncomingSms,
    link: ProviderLink,
    now_ms: i64,
) -> Result<(RawSms, bool)> {
    if input.sim_slot > 1 {
        return Err(StoreError::Invalid("simSlot must be 0 or 1"));
    }
    if !is_valid_timestamp_ms(input.timestamp_ms.unwrap_or(now_ms)) {
        return Err(StoreError::Invalid("timestampMs out of range"));
    }
    let lookup = match link {
        ProviderLink::None => None,
        ProviderLink::Sms(p) => Some(("provider_id", p)),
        ProviderLink::Mms(p) => Some(("mms_id", p)),
    };
    if let Some((col, pid)) = lookup {
        let sql = format!(
            "SELECT {} FROM messages WHERE {col} = ?1",
            crate::query::RAW_COLS
        );
        let existing = tx
            .prepare_cached(&sql)?
            .query_row([pid], crate::query::raw_from_row)
            .optional()?;
        if let Some(raw) = existing {
            return Ok((raw, false));
        }
    }
    let normalized = js::trim(&input.sender).to_string();
    let existing: Option<(i64, Option<String>)> = tx
        .prepare_cached(
            "SELECT thread_id, contact_name FROM messages WHERE sender_lc = ?1
             ORDER BY ins_seq LIMIT 1",
        )?
        .query_row([normalized.to_lowercase()], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let next_id = allocate(tx, IdKind::Message)?;
    let thread_id = match &existing {
        Some((t, _)) => *t,
        None => allocate(tx, IdKind::Thread)?,
    };
    let contact_name = input
        .contact_name
        .as_deref()
        .map(js::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| existing.and_then(|(_, c)| c));
    let sms = RawSms {
        id: next_id,
        thread_id,
        sender: normalized,
        contact_name,
        body: js::trim(&input.body).to_string(),
        timestamp_ms: input.timestamp_ms.unwrap_or(now_ms),
        is_known_contact: input.is_known_contact,
        is_outgoing: false,
        sim_slot: input.sim_slot,
        is_read: Some(false),
        is_starred: Some(false),
        protocol: Some(input.protocol.unwrap_or(MessageProtocol::Sms)),
        rcs_status: None,
        rcs_rich_card: None,
    };
    let a = engine.analyze(&sms);
    insert_message(tx, &sms, &a)?;
    match link {
        ProviderLink::None => {}
        ProviderLink::Sms(pid) => {
            tx.execute(
                "UPDATE messages SET provider_id = ?2, provider_kind = 'sms' WHERE id = ?1",
                params![sms.id, pid],
            )?;
        }
        ProviderLink::Mms(pid) => {
            tx.execute(
                "UPDATE messages SET mms_id = ?2, provider_kind = 'mms' WHERE id = ?1",
                params![sms.id, pid],
            )?;
        }
    }
    tx.execute(
        "DELETE FROM archived_threads WHERE thread_id = ?1",
        [thread_id],
    )?;
    recompute_thread(tx, thread_id)?;
    Ok((sms, true))
}
