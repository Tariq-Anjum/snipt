use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};
use serde::de::DeserializeOwned;
use sms_engine::stocks::parse_stock_sms;
use sms_engine::{
    Analysis, SmsEngine,
    inbox_tab::{InboxTabInput, inbox_tab},
};
use sms_types::portfolio_data::{
    ManualTransaction, PortfolioChange, PortfolioData, SavingsGoal, StockLtp, TransactionOverride,
};
use sms_types::stocks::{StockTrade, TradeSide, TradeSource};
use sms_types::{InboxTab, RawSms, TxnDirection, time::is_valid_timestamp_ms};

use crate::{Result, Store, StoreError, ingest::enum_str, write_tx};

const EPF_KEY: &str = "finance.epfBalance";

fn nonnegative(value: f64) -> bool {
    value.is_finite() && value >= 0.0
}

fn id_valid(id: &str) -> bool {
    !id.trim().is_empty() && id.len() <= 256
}

fn symbol_valid(symbol: &str) -> bool {
    id_valid(symbol)
        && symbol.len() <= 20
        && symbol
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'&' | b'-' | b'.' | b'_'))
}

fn save_trade(conn: &Connection, trade: &StockTrade, replace: bool) -> Result<()> {
    if !id_valid(&trade.id)
        || !symbol_valid(&trade.symbol)
        || !is_valid_timestamp_ms(trade.timestamp_ms)
        || !nonnegative(trade.price)
        || trade.price == 0.0
        || !nonnegative(trade.quantity)
        || trade.quantity == 0.0
        || !nonnegative(trade.fees)
        || !(trade.quantity * trade.price + trade.fees).is_finite()
    {
        return Err(StoreError::Invalid("invalid stock trade"));
    }
    conn.prepare_cached(
        "INSERT INTO stock_trades(id,symbol,company_name,exchange,side,quantity,price_per_share,
          charges,broker,timestamp_ms,source,source_sms_id,raw_sms,note)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)
         ON CONFLICT(id) DO UPDATE SET symbol=excluded.symbol,company_name=excluded.company_name,
          exchange=excluded.exchange,side=excluded.side,quantity=excluded.quantity,
          price_per_share=excluded.price_per_share,charges=excluded.charges,broker=excluded.broker,
          timestamp_ms=excluded.timestamp_ms,source=excluded.source,source_sms_id=excluded.source_sms_id,
          raw_sms=excluded.raw_sms,note=excluded.note WHERE ?15 AND stock_trades.source_sms_id IS NULL",
    )?.execute(params![trade.id, trade.symbol.to_ascii_uppercase(), trade.company_name,
        enum_str(&trade.exchange), enum_str(&trade.side), trade.quantity, trade.price, trade.fees,
        trade.broker, trade.timestamp_ms, enum_str(&trade.source), trade.source_sms_id,
        trade.source_body, trade.note, replace])?;
    Ok(())
}

pub(crate) fn ingest_stock(conn: &Connection, sms: &RawSms, analysis: &Analysis) -> Result<()> {
    if sms.is_outgoing || sms.is_known_contact {
        return Ok(());
    }
    if let Some(trade) = parse_stock_sms(&sms.body, &sms.sender, sms.timestamp_ms, Some(sms.id)) {
        if trade.side == TradeSide::Dividend {
            // Automatic dividends are posted payouts, not announcements or mutual fund scheme names.
            let text = sms.body.to_ascii_lowercase();
            if !text.contains("credited") && !text.contains("paid") && !text.contains("received") {
                return Ok(());
            }
        }
        if !symbol_valid(&trade.symbol) || !(trade.quantity * trade.price).is_finite() {
            return Ok(());
        }
        let tab = inbox_tab(InboxTabInput {
            sender: &sms.sender,
            sender_kind: &analysis.sender_kind,
            body: &sms.body,
            classification: &analysis.classification,
            finance_parsed: analysis.transaction.as_ref(),
            is_saved_contact: sms.is_known_contact,
            has_otp: analysis.otp.is_some(),
        });
        // A finance alert can be a dividend, but a fund holding isn't an equity trade.
        if tab != InboxTab::Trading || sms.body.to_ascii_lowercase().contains("folio") {
            return Ok(());
        }
        save_trade(conn, &trade, false)?;
    }
    Ok(())
}

pub(crate) fn backfill_stocks(conn: &Connection) -> Result<()> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {} FROM messages WHERE is_outgoing = 0 AND is_known_contact = 0",
        crate::query::RAW_COLS
    ))?;
    let engine = SmsEngine::new();
    for row in stmt.query_map([], crate::query::raw_from_row)? {
        let sms = row?;
        ingest_stock(conn, &sms, &engine.analyze(&sms))?;
    }
    Ok(())
}

fn save_price(conn: &Connection, symbol: &str, quote: &StockLtp) -> Result<()> {
    if !symbol_valid(symbol)
        || !nonnegative(quote.price)
        || quote.price == 0.0
        || !is_valid_timestamp_ms(quote.updated_at_ms)
    {
        return Err(StoreError::Invalid("invalid stock price"));
    }
    conn.prepare_cached(
        "INSERT INTO stock_ltp(symbol,price,updated_at_ms) VALUES (?1,?2,?3)
         ON CONFLICT(symbol) DO UPDATE SET price=excluded.price,updated_at_ms=excluded.updated_at_ms
         WHERE excluded.updated_at_ms >= stock_ltp.updated_at_ms",
    )?
    .execute(params![
        symbol.to_ascii_uppercase(),
        quote.price,
        quote.updated_at_ms
    ])?;
    Ok(())
}

fn save_transaction(conn: &Connection, entry: &ManualTransaction, replace: bool) -> Result<()> {
    if !id_valid(&entry.id)
        || entry.id.starts_with("sms-")
        || !nonnegative(entry.amount)
        || entry.amount == 0.0
        || !is_valid_timestamp_ms(entry.timestamp_ms)
        || entry.direction == TxnDirection::Unknown
        || entry.category.trim().is_empty()
    {
        return Err(StoreError::Invalid("invalid manual transaction"));
    }
    conn.prepare_cached(
        "INSERT INTO manual_transactions(id,direction,amount,category,note,date_iso,timestamp_ms,payment_method)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8) ON CONFLICT(id) DO UPDATE SET
         direction=excluded.direction,amount=excluded.amount,category=excluded.category,note=excluded.note,
         date_iso=excluded.date_iso,timestamp_ms=excluded.timestamp_ms,payment_method=excluded.payment_method WHERE ?9",
    )?.execute(params![entry.id, enum_str(&entry.direction), entry.amount, entry.category,
        entry.note, entry.date_iso, entry.timestamp_ms, entry.payment_method, replace])?;
    Ok(())
}

fn save_override(
    conn: &Connection,
    id: &str,
    value: &TransactionOverride,
    replace: bool,
) -> Result<()> {
    if !id_valid(id) {
        return Err(StoreError::Invalid("invalid transaction id"));
    }
    conn.prepare_cached(
        "INSERT INTO txn_overrides(id,category,subcategory,note,flagged) VALUES (?1,?2,?3,?4,?5)
         ON CONFLICT(id) DO UPDATE SET category=excluded.category,subcategory=excluded.subcategory,
         note=excluded.note,flagged=excluded.flagged WHERE ?6",
    )?
    .execute(params![
        id,
        value.category,
        value.subcategory,
        value.note,
        value.flagged,
        replace
    ])?;
    Ok(())
}

fn save_goal(conn: &Connection, goal: &SavingsGoal, replace: bool) -> Result<()> {
    if !id_valid(&goal.id)
        || goal.title.trim().is_empty()
        || !nonnegative(goal.target_amount)
        || goal.target_amount == 0.0
        || !nonnegative(goal.saved_amount)
    {
        return Err(StoreError::Invalid("invalid savings goal"));
    }
    conn.prepare_cached(
        "INSERT INTO savings_goals(id,title,nickname,target_amount,saved_amount,start_date,target_date)
         VALUES (?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(id) DO UPDATE SET title=excluded.title,nickname=excluded.nickname,
         target_amount=excluded.target_amount,saved_amount=excluded.saved_amount,start_date=excluded.start_date,
         target_date=excluded.target_date WHERE ?8",
    )?.execute(params![goal.id, goal.title, goal.nickname, goal.target_amount, goal.saved_amount,
        goal.start_date_iso, goal.target_date_iso, replace])?;
    Ok(())
}

fn save_epf(conn: &Connection, balance: f64, replace: bool) -> Result<()> {
    if !nonnegative(balance) {
        return Err(StoreError::Invalid("invalid EPF balance"));
    }
    conn.prepare_cached(
        "INSERT INTO settings(key,json) VALUES (?1,?2)
         ON CONFLICT(key) DO UPDATE SET json=excluded.json WHERE ?3",
    )?
    .execute(params![EPF_KEY, balance.to_string(), replace])?;
    Ok(())
}

fn read_rows<T: DeserializeOwned>(conn: &Connection, sql: &str) -> Result<Vec<T>> {
    let mut stmt = conn.prepare_cached(sql)?;
    stmt.query_map([], |row| row.get::<_, String>(0))?
        .map(|row| Ok(serde_json::from_str(&row?)?))
        .collect()
}

impl Store {
    pub fn portfolio_data(&self) -> Result<PortfolioData> {
        let stock_trades = read_rows(&self.conn, "SELECT json_object(
            'id',id,'symbol',symbol,'companyName',company_name,'exchange',exchange,'side',side,
            'quantity',quantity,'price',price_per_share,'fees',charges,'timestampMs',timestamp_ms,
            'broker',broker,'note',note,'source',source,'sourceSmsId',source_sms_id,'sourceBody',raw_sms)
         FROM stock_trades ORDER BY timestamp_ms,rowid")?;
        let stock_ltp = read_rows::<(String, StockLtp)>(
            &self.conn,
            "SELECT json_array(symbol,
            json_object('price',price,'updatedAtMs',updated_at_ms)) FROM stock_ltp",
        )?
        .into_iter()
        .collect();
        let manual_transactions = read_rows(
            &self.conn,
            "SELECT json_object(
            'id',id,'direction',direction,'amount',amount,'category',category,'note',note,
            'timestampMs',timestamp_ms,'dateIso',date_iso,'paymentMethod',payment_method)
         FROM manual_transactions ORDER BY timestamp_ms DESC,rowid DESC",
        )?;
        let txn_overrides = read_rows::<(String, TransactionOverride)>(
            &self.conn,
            "SELECT json_array(
            id,json_object('category',category,'subcategory',subcategory,'note',note,
            'flagged',json(CASE flagged WHEN 1 THEN 'true' WHEN 0 THEN 'false' ELSE 'null' END)))
         FROM txn_overrides",
        )?
        .into_iter()
        .collect();
        let savings_goals = read_rows(
            &self.conn,
            "SELECT json_object(
            'id',id,'title',title,'nickname',nickname,'targetAmount',target_amount,
            'savedAmount',saved_amount,'startDateIso',start_date,'targetDateIso',target_date)
         FROM savings_goals ORDER BY rowid DESC",
        )?;
        let epf: Option<String> = self
            .conn
            .prepare_cached("SELECT json FROM settings WHERE key = ?1")?
            .query_row([EPF_KEY], |row| row.get(0))
            .optional()?;
        Ok(PortfolioData {
            stock_trades,
            stock_ltp,
            manual_transactions,
            txn_overrides,
            savings_goals,
            epf_balance: epf.map(|text| serde_json::from_str(&text)).transpose()?,
            payment_method_overrides: crate::payment_methods::read_overrides(&self.conn)?,
        })
    }

    pub fn update_portfolio_data(&mut self, change: &PortfolioChange, now_ms: i64) -> Result<()> {
        use PortfolioChange::*;
        let tx = write_tx(&mut self.conn)?;
        match change {
            SaveTrade { trade } => {
                if trade.source_sms_id.is_some()
                    || trade.source != TradeSource::Manual
                    || trade.id.starts_with("sms-trd-")
                    || trade.id.starts_with("sms-div-")
                {
                    return Err(StoreError::Invalid("only manual trades can be edited"));
                }
                save_trade(&tx, trade, true)?;
            }
            DeleteTrade { id } => {
                tx.execute(
                    "DELETE FROM stock_trades WHERE id = ?1 AND source_sms_id IS NULL",
                    [id],
                )?;
            }
            SetPrice { symbol, price } => save_price(
                &tx,
                symbol,
                &StockLtp {
                    price: *price,
                    updated_at_ms: now_ms,
                },
            )?,
            SaveTransaction { transaction } => save_transaction(&tx, transaction, true)?,
            DeleteTransaction { id } => {
                tx.execute("DELETE FROM manual_transactions WHERE id = ?1", [id])?;
                if !id.starts_with("sms-") {
                    tx.execute("DELETE FROM txn_overrides WHERE id = ?1", [id])?;
                }
            }
            SetOverride {
                id,
                value: Some(value),
            } => save_override(&tx, id, value, true)?,
            SetOverride { id, value: None } => {
                tx.execute("DELETE FROM txn_overrides WHERE id = ?1", [id])?;
            }
            SaveGoal { goal } => save_goal(&tx, goal, true)?,
            DeleteGoal { id } => {
                tx.execute("DELETE FROM savings_goals WHERE id = ?1", [id])?;
            }
            SetEpf { balance } => save_epf(&tx, *balance, true)?,
        }
        tx.commit()?;
        Ok(())
    }
}

pub(crate) fn merge_portfolio(
    conn: &Connection,
    data: &PortfolioData,
    message_ids: &HashMap<i64, i64>,
) -> Result<()> {
    for trade in &data.stock_trades {
        if let Some(source) = trade.source_sms_id {
            if let Some(mapped) = message_ids.get(&source) {
                let mut trade = trade.clone();
                let tag = if trade.side == TradeSide::Dividend {
                    "div"
                } else {
                    "trd"
                };
                trade.id = format!("sms-{tag}-{mapped}-{}", trade.symbol.to_ascii_uppercase());
                trade.source_sms_id = Some(*mapped);
                save_trade(conn, &trade, false)?;
            }
        } else {
            save_trade(conn, trade, false)?;
        }
    }
    for (symbol, price) in &data.stock_ltp {
        save_price(conn, symbol, price)?;
    }
    for entry in &data.manual_transactions {
        save_transaction(conn, entry, false)?;
    }
    for (id, value) in &data.txn_overrides {
        if let Some(rest) = id.strip_prefix("sms-") {
            if let Some(mapped) = rest
                .parse::<i64>()
                .ok()
                .and_then(|source| message_ids.get(&source))
            {
                save_override(conn, &format!("sms-{mapped}"), value, false)?;
            }
        } else {
            save_override(conn, id, value, false)?;
        }
    }
    for goal in &data.savings_goals {
        save_goal(conn, goal, false)?;
    }
    if let Some(balance) = data.epf_balance {
        save_epf(conn, balance, false)?;
    }
    crate::payment_methods::merge_overrides(conn, &data.payment_method_overrides)
}
