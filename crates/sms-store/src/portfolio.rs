use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;
use sha2::{Digest, Sha256};
use sms_crypto::message_vault::Key;
use sms_engine::stocks::parse_stock_sms;
use sms_engine::{
    Analysis, SmsEngine,
    inbox_tab::{InboxTabInput, inbox_tab},
};
use sms_types::portfolio_data::{
    ManualTransaction, PortfolioChange, PortfolioData, PortfolioMergeReport, SavingsGoal, StockLtp,
    TransactionOverride,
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

pub(crate) fn validate_trade(trade: &StockTrade) -> Result<()> {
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
    Ok(())
}

fn load_trade_by_id(conn: &Connection, id: &str) -> Result<Option<StockTrade>> {
    conn.prepare_cached(&format!("{TRADE_JSON} WHERE id = ?1"))?
        .query_row([id], |row| row.get::<_, String>(0))
        .optional()?
        .map(|json| Ok(serde_json::from_str(&json)?))
        .transpose()
}

fn insert_trade(conn: &Connection, id: &str, trade: &StockTrade) -> Result<()> {
    conn.prepare_cached(
        "INSERT INTO stock_trades(id,symbol,company_name,exchange,side,quantity,price_per_share,
          charges,broker,timestamp_ms,source,source_sms_id,raw_sms,note,hidden)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
    )?
    .execute(params![
        id,
        trade.symbol.to_ascii_uppercase(),
        trade.company_name,
        enum_str(&trade.exchange),
        enum_str(&trade.side),
        trade.quantity,
        trade.price,
        trade.fees,
        trade.broker,
        trade.timestamp_ms,
        enum_str(&trade.source),
        trade.source_sms_id,
        trade.source_body,
        trade.note,
        trade.hidden
    ])?;
    Ok(())
}

/// Writes one trade; returns whether a row was inserted or updated.
pub(crate) fn save_trade(conn: &Connection, trade: &StockTrade, replace: bool) -> Result<bool> {
    validate_trade(trade)?;
    if replace
        && let Some(existing) = load_trade_by_id(conn, &trade.id)?
        && existing.source == TradeSource::Manual
        && existing.source_sms_id.is_none()
    {
        let changed = conn.prepare_cached(
            "UPDATE stock_trades SET symbol=?2,company_name=?3,exchange=?4,side=?5,quantity=?6,
              price_per_share=?7,charges=?8,broker=?9,timestamp_ms=?10,source=?11,source_sms_id=?12,
              raw_sms=?13,note=?14 WHERE id=?1",
        )?.execute(params![
            trade.id, trade.symbol.to_ascii_uppercase(), trade.company_name,
            enum_str(&trade.exchange), enum_str(&trade.side), trade.quantity, trade.price, trade.fees,
            trade.broker, trade.timestamp_ms, enum_str(&trade.source), trade.source_sms_id,
            trade.source_body, trade.note
        ])?;
        return Ok(changed > 0);
    }
    match merge_slot(trade, |id| load_trade_by_id(conn, id))? {
        Slot::New(id) => {
            insert_trade(conn, &id, trade)?;
            Ok(true)
        }
        Slot::Existing(id) => {
            if trade.hidden {
                conn.prepare_cached(
                    "UPDATE stock_trades SET hidden = 1
                     WHERE id = ?1 AND hidden = 0 AND (source_sms_id IS NOT NULL OR source = 'sms')",
                )?.execute([&id])?;
            }
            Ok(false)
        }
    }
}

pub(crate) fn ingest_stock(conn: &Connection, sms: &RawSms, analysis: &Analysis) -> Result<()> {
    if let Some(trade) = stock_from_sms(sms, analysis) {
        save_trade(conn, &trade, false)?;
    }
    Ok(())
}

pub(crate) fn stock_from_sms(sms: &RawSms, analysis: &Analysis) -> Option<StockTrade> {
    if sms.is_outgoing || sms.is_known_contact {
        return None;
    }
    let trade = parse_stock_sms(&sms.body, &sms.sender, sms.timestamp_ms, Some(sms.id))?;
    let text = sms.body.to_ascii_lowercase();
    // Automatic dividends are posted payouts, not announcements or mutual fund scheme names.
    if trade.side == TradeSide::Dividend
        && !text.contains("credited") && !text.contains("paid") && !text.contains("received")
    {
        return None;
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
    (tab == InboxTab::Trading && !text.contains("folio") && validate_trade(&trade).is_ok())
        .then_some(trade)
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

/// `insert_only` keeps an existing quote (legacy import); otherwise the newer quote wins.
fn save_price(
    conn: &Connection,
    symbol: &str,
    quote: &StockLtp,
    insert_only: bool,
) -> Result<bool> {
    if !symbol_valid(symbol)
        || !nonnegative(quote.price)
        || quote.price == 0.0
        || !is_valid_timestamp_ms(quote.updated_at_ms)
    {
        return Err(StoreError::Invalid("invalid stock price"));
    }
    let changed = conn
        .prepare_cached(
            "INSERT INTO stock_ltp(symbol,price,updated_at_ms) VALUES (?1,?2,?3)
         ON CONFLICT(symbol) DO UPDATE SET price=excluded.price,updated_at_ms=excluded.updated_at_ms
         WHERE NOT ?4 AND excluded.updated_at_ms >= stock_ltp.updated_at_ms",
        )?
        .execute(params![
            symbol.to_ascii_uppercase(),
            quote.price,
            quote.updated_at_ms,
            insert_only
        ])?;
    Ok(changed > 0)
}

fn save_transaction(conn: &Connection, entry: &ManualTransaction, replace: bool) -> Result<bool> {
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
    let changed = conn.prepare_cached(
        "INSERT INTO manual_transactions(id,direction,amount,category,note,date_iso,timestamp_ms,payment_method)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8) ON CONFLICT(id) DO UPDATE SET
         direction=excluded.direction,amount=excluded.amount,category=excluded.category,note=excluded.note,
         date_iso=excluded.date_iso,timestamp_ms=excluded.timestamp_ms,payment_method=excluded.payment_method WHERE ?9",
    )?.execute(params![entry.id, enum_str(&entry.direction), entry.amount, entry.category,
        entry.note, entry.date_iso, entry.timestamp_ms, entry.payment_method, replace])?;
    Ok(changed > 0)
}

fn save_override(
    conn: &Connection,
    id: &str,
    value: &TransactionOverride,
    replace: bool,
) -> Result<bool> {
    if !id_valid(id) {
        return Err(StoreError::Invalid("invalid transaction id"));
    }
    let changed = conn
        .prepare_cached(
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
    Ok(changed > 0)
}

fn save_goal(conn: &Connection, goal: &SavingsGoal, replace: bool) -> Result<bool> {
    if !id_valid(&goal.id)
        || goal.title.trim().is_empty()
        || !nonnegative(goal.target_amount)
        || goal.target_amount == 0.0
        || !nonnegative(goal.saved_amount)
    {
        return Err(StoreError::Invalid("invalid savings goal"));
    }
    let changed = conn.prepare_cached(
        "INSERT INTO savings_goals(id,title,nickname,target_amount,saved_amount,start_date,target_date)
         VALUES (?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(id) DO UPDATE SET title=excluded.title,nickname=excluded.nickname,
         target_amount=excluded.target_amount,saved_amount=excluded.saved_amount,start_date=excluded.start_date,
         target_date=excluded.target_date WHERE ?8",
    )?.execute(params![goal.id, goal.title, goal.nickname, goal.target_amount, goal.saved_amount,
        goal.start_date_iso, goal.target_date_iso, replace])?;
    Ok(changed > 0)
}

fn save_epf(conn: &Connection, balance: f64, replace: bool) -> Result<bool> {
    if !nonnegative(balance) {
        return Err(StoreError::Invalid("invalid EPF balance"));
    }
    let changed = conn
        .prepare_cached(
            "INSERT INTO settings(key,json) VALUES (?1,?2)
         ON CONFLICT(key) DO UPDATE SET json=excluded.json WHERE ?3",
        )?
        .execute(params![EPF_KEY, balance.to_string(), replace])?;
    Ok(changed > 0)
}

fn read_rows<T: DeserializeOwned>(conn: &Connection, sql: &str) -> Result<Vec<T>> {
    let mut stmt = conn.prepare_cached(sql)?;
    stmt.query_map([], |row| row.get::<_, String>(0))?
        .map(|row| Ok(serde_json::from_str(&row?)?))
        .collect()
}

const TRADE_JSON: &str = "SELECT json_object(
            'id',id,'symbol',symbol,'companyName',company_name,'exchange',exchange,'side',side,
            'quantity',quantity,'price',price_per_share,'fees',charges,'timestampMs',timestamp_ms,
            'broker',broker,'note',note,'source',source,'sourceSmsId',source_sms_id,'sourceBody',raw_sms,
            'hidden',json(CASE hidden WHEN 1 THEN 'true' ELSE 'false' END))
         FROM stock_trades";

pub(crate) fn trades_for_sms(conn: &Connection, id: i64) -> Result<Vec<StockTrade>> {
    conn.prepare_cached(&format!("{TRADE_JSON} WHERE source_sms_id = ?1 ORDER BY rowid"))?
        .query_map([id], |row| row.get::<_, String>(0))?
        .map(|row| Ok(serde_json::from_str(&row?)?))
        .collect()
}

pub(crate) fn has_sms_trade_id(id: &str) -> bool {
    id.starts_with("sms-trd-") || id.starts_with("sms-div-")
}

pub(crate) fn encoded_sms_trade_id(trade_id: &str) -> Option<i64> {
    trade_id
        .strip_prefix("sms-trd-")
        .or_else(|| trade_id.strip_prefix("sms-div-"))
        .and_then(|rest| rest.split_once('-'))
        .and_then(|(id, _)| id.parse::<i64>().ok())
        .filter(|&id| id > 0)
}

pub(crate) fn same_trade_details_ignoring_hidden(a: &StockTrade, b: &StockTrade) -> bool {
    a.symbol.eq_ignore_ascii_case(&b.symbol)
        && a.company_name == b.company_name
        && a.exchange == b.exchange
        && a.side == b.side
        && a.quantity == b.quantity
        && a.price == b.price
        && a.fees == b.fees
        && a.timestamp_ms == b.timestamp_ms
        && a.broker == b.broker
        && a.note == b.note
        && a.source == b.source
        && a.source_sms_id == b.source_sms_id
        && a.source_body == b.source_body
}

pub(crate) fn same_trade_details(a: &StockTrade, b: &StockTrade) -> bool {
    same_trade_details_ignoring_hidden(a, b) && a.hidden == b.hidden
}

fn trade_digest(t: &StockTrade) -> String {
    let mut norm = t.clone();
    norm.id = String::new();
    norm.hidden = false;
    norm.symbol = norm.symbol.to_ascii_uppercase();
    let mut hasher = Sha256::new();
    hasher.update(t.id.as_bytes());
    hasher.update([0u8]);
    hasher.update(serde_json::to_vec(&norm).expect("StockTrade serialization cannot fail"));
    hasher.finalize()[..16]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub(crate) fn derived_trade_id(t: &StockTrade) -> String {
    let base = t
        .id
        .strip_prefix("sms-")
        .map_or_else(|| t.id.clone(), |rest| format!("st-{rest}"));
    let mut end = base.len().min(200);
    while !base.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}~{}", &base[..end], trade_digest(t))
}

/// R2: same id + same details (ignoring hidden) is the same record; a different record under a
/// taken id goes to its derived id; a taken derived id means it was merged before. Never looks at other ids.
pub(crate) enum Slot {
    Existing(String),
    New(String),
}

pub(crate) fn merge_slot(
    t: &StockTrade,
    mut get: impl FnMut(&str) -> Result<Option<StockTrade>>,
) -> Result<Slot> {
    let Some(existing) = get(&t.id)? else {
        return Ok(Slot::New(t.id.clone()));
    };
    if same_trade_details_ignoring_hidden(&existing, t) {
        return Ok(Slot::Existing(t.id.clone()));
    }
    let derived = derived_trade_id(t);
    Ok(if get(&derived)?.is_some() {
        Slot::Existing(derived)
    } else {
        Slot::New(derived)
    })
}

pub(crate) fn push_unique_trade(trades: &mut Vec<StockTrade>, mut trade: StockTrade) {
    match merge_slot(&trade, |id| Ok(trades.iter().find(|e| e.id == id).cloned()))
        .expect("infallible")
    {
        Slot::Existing(id) => {
            if trade.hidden
                && let Some(existing) = trades.iter_mut().find(|e| e.id == id)
                && (existing.source_sms_id.is_some() || existing.source == TradeSource::Sms)
            {
                existing.hidden = true;
            }
        }
        Slot::New(id) => {
            trade.id = id;
            trades.push(trade);
        }
    }
}

pub(crate) fn legacy_trade_is_replaced(trade: &StockTrade, candidates: &[StockTrade]) -> bool {
    trade.source == TradeSource::Sms
        && trade.source_sms_id.is_some()
        && candidates.iter().any(|rebuilt| {
            has_sms_trade_id(&rebuilt.id) && same_trade_details(trade, rebuilt)
        })
}

pub(crate) fn linked_legacy_sms_trades(conn: &Connection) -> Result<Vec<StockTrade>> {
    read_rows(conn, &format!("{TRADE_JSON} WHERE source = 'sms' AND source_sms_id IS NOT NULL
        AND id NOT GLOB 'sms-trd-*' AND id NOT GLOB 'sms-div-*'"))
}

pub(crate) fn remap_trade(trade: &mut StockTrade, id: i64) {
    if trade.source_sms_id != Some(id) {
        let tag = if trade.side == TradeSide::Dividend { "div" } else { "trd" };
        if has_sms_trade_id(&trade.id) {
            trade.id = format!("sms-{tag}-{id}-{}", trade.symbol.to_ascii_uppercase());
        }
        trade.source_sms_id = Some(id);
    }
}

impl Store {
    pub fn portfolio_data(&self) -> Result<PortfolioData> {
        self.portfolio_data_with_vault(None)
    }

    pub fn portfolio_data_with_vault(&self, key: Option<&Key>) -> Result<PortfolioData> {
        let mut stock_trades = read_rows(&self.conn, &format!(
            "{TRADE_JSON} WHERE NOT EXISTS (
                SELECT 1 FROM messages m JOIN vault_threads v USING(thread_id)
                WHERE m.id = stock_trades.source_sms_id
            ) ORDER BY timestamp_ms,rowid"
        ))?;
        if let Some(key) = key {
            for trade in self.vault_trades(key)? {
                push_unique_trade(&mut stock_trades, trade);
            }
            stock_trades.sort_by_key(|trade| trade.timestamp_ms);
        }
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
        self.update_portfolio_with_vault(change, now_ms, None)
    }

    pub fn update_portfolio_with_vault(
        &mut self,
        change: &PortfolioChange,
        now_ms: i64,
        key: Option<&Key>,
    ) -> Result<()> {
        use PortfolioChange::*;
        let tx = write_tx(&mut self.conn)?;
        match change {
            SaveTrade { trade } => {
                if trade.source_sms_id.is_some()
                    || trade.source != TradeSource::Manual
                    || has_sms_trade_id(&trade.id)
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
            HideTrade { id, hidden } => {
                if let Some(key) = key {
                    crate::vault::hide_trade(&tx, id, *hidden, key)?;
                }
                // Only SMS-derived trades are hidden; manual ones are deleted instead.
                tx.execute(
                    "UPDATE stock_trades SET hidden = ?2
                     WHERE id = ?1 AND (source_sms_id IS NOT NULL OR source = 'sms')",
                    params![id, hidden],
                )?;
            }
            SetPrice { symbol, price } => {
                save_price(
                    &tx,
                    symbol,
                    &StockLtp {
                        price: *price,
                        updated_at_ms: now_ms,
                    },
                    false,
                )?;
            }
            SaveTransaction { transaction } => {
                save_transaction(&tx, transaction, true)?;
            }
            DeleteTransaction { id } => {
                tx.execute("DELETE FROM manual_transactions WHERE id = ?1", [id])?;
                if !id.starts_with("sms-") {
                    tx.execute("DELETE FROM txn_overrides WHERE id = ?1", [id])?;
                }
            }
            SetOverride {
                id,
                value: Some(value),
            } => {
                save_override(&tx, id, value, true)?;
            }
            SetOverride { id, value: None } => {
                tx.execute("DELETE FROM txn_overrides WHERE id = ?1", [id])?;
            }
            SaveGoal { goal } => {
                save_goal(&tx, goal, true)?;
            }
            DeleteGoal { id } => {
                tx.execute("DELETE FROM savings_goals WHERE id = ?1", [id])?;
            }
            SetEpf { balance } => {
                save_epf(&tx, *balance, true)?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}

/// Counts one merged record: a written row is imported, a record that fails validation is skipped
/// (one bad entry never aborts a restore or an import), a database error is propagated.
fn tally(result: Result<bool>, report: &mut PortfolioMergeReport) -> Result<()> {
    match result {
        Ok(true) => report.imported += 1,
        Ok(false) => {}
        Err(StoreError::Invalid(_)) => report.skipped += 1,
        Err(error) => return Err(error),
    }
    Ok(())
}

/// Merges portfolio records: existing rows win, so repeating a merge changes nothing.
/// `legacy` keeps existing quotes instead of taking the newer one.
pub(crate) fn merge_portfolio(
    conn: &Connection,
    data: &PortfolioData,
    message_ids: &HashMap<i64, i64>,
    legacy: bool,
) -> Result<PortfolioMergeReport> {
    let mut report = PortfolioMergeReport::default();
    merge_trades(conn, &data.stock_trades, message_ids, legacy, &mut report)?;
    for (symbol, price) in &data.stock_ltp {
        tally(save_price(conn, symbol, price, legacy), &mut report)?;
    }
    for entry in &data.manual_transactions {
        tally(save_transaction(conn, entry, false), &mut report)?;
    }
    for (id, value) in &data.txn_overrides {
        if let Some(rest) = id.strip_prefix("sms-") {
            if let Some(mapped) = rest
                .parse::<i64>()
                .ok()
                .and_then(|source| message_ids.get(&source))
            {
                tally(
                    save_override(conn, &format!("sms-{mapped}"), value, false),
                    &mut report,
                )?;
            }
        } else {
            tally(save_override(conn, id, value, false), &mut report)?;
        }
    }
    for goal in &data.savings_goals {
        tally(save_goal(conn, goal, false), &mut report)?;
    }
    if let Some(balance) = data.epf_balance {
        tally(save_epf(conn, balance, false), &mut report)?;
    }
    crate::payment_methods::merge_overrides(conn, &data.payment_method_overrides)?;
    Ok(report)
}

fn place_one_trade(
    conn: &Connection,
    mapped: i64,
    mut trade: StockTrade,
    legacy: bool,
    protected: &mut HashMap<i64, Vec<StockTrade>>,
    report: &mut PortfolioMergeReport,
) -> Result<()> {
    remap_trade(&mut trade, mapped);
    if crate::vault::needs_sealed_trade(conn, mapped, legacy)? {
        if validate_trade(&trade).is_ok() {
            protected.entry(mapped).or_default().push(trade);
        } else {
            report.skipped += 1;
        }
    } else {
        tally(save_trade(conn, &trade, false), report)?;
    }
    Ok(())
}

fn flush_sealed_trades(
    conn: &Connection,
    protected: HashMap<i64, Vec<StockTrade>>,
    legacy: bool,
    report: &mut PortfolioMergeReport,
) -> Result<()> {
    for (id, trades) in protected {
        if legacy {
            crate::vault::import_sealed_legacy_trades(conn, id, &trades)?;
            report.imported += trades.len();
        } else {
            crate::vault::import_sealed_trades(conn, id, &trades)?;
        }
    }
    Ok(())
}

pub(crate) fn place_message_trades(
    conn: &Connection,
    mapped: i64,
    trades: Vec<StockTrade>,
    legacy: bool,
) -> Result<()> {
    let mut protected = HashMap::new();
    let mut report = PortfolioMergeReport::default();
    for trade in trades {
        place_one_trade(conn, mapped, trade, legacy, &mut protected, &mut report)?;
    }
    flush_sealed_trades(conn, protected, legacy, &mut report)
}

fn merge_trades(
    conn: &Connection,
    trades: &[StockTrade],
    message_ids: &HashMap<i64, i64>,
    legacy: bool,
    report: &mut PortfolioMergeReport,
) -> Result<()> {
    let mut protected = HashMap::<i64, Vec<StockTrade>>::new();
    for trade in trades {
        let mut trade = trade.clone();
        if let Some(source) = trade.source_sms_id {
            let Some(&mapped) = message_ids.get(&source) else {
                if has_sms_trade_id(&trade.id) {
                    report.skipped += 1;
                } else {
                    trade.source_sms_id = None;
                    tally(save_trade(conn, &trade, false), report)?;
                }
                continue;
            };
            place_one_trade(conn, mapped, trade, legacy, &mut protected, report)?;
        } else {
            tally(save_trade(conn, &trade, false), report)?;
        }
    }
    flush_sealed_trades(conn, protected, legacy, report)
}

fn row_exists(conn: &Connection, message_id: i64) -> Result<bool> {
    Ok(conn
        .prepare_cached("SELECT 1 FROM messages WHERE id = ?1")?
        .query_row([message_id], |_| Ok(()))
        .optional()?
        .is_some())
}

/// Reads the array at `key`, keeping entries that parse and counting the rest as skipped.
fn lenient_list<T: DeserializeOwned>(root: &Value, key: &str, skipped: &mut usize) -> Vec<T> {
    let Some(items) = root.get(key).and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| match serde_json::from_value(item.clone()) {
            Ok(value) => Some(value),
            Err(_) => {
                *skipped += 1;
                None
            }
        })
        .collect()
}

impl Store {
    /// One-time move of the portfolio the web UI kept in `localStorage` (stock trades, quotes,
    /// manual transactions, overrides, goals, EPF balance) into the database. `json` has the
    /// `PortfolioData` shape; quotes may be plain numbers. Records merge without replacing what is
    /// already stored. Invalid entries are skipped and counted. Locked vault imports are checked
    /// for duplicates when their encrypted trades are opened.
    pub fn import_legacy_portfolio(
        &mut self,
        json: &str,
        now_ms: i64,
    ) -> Result<PortfolioMergeReport> {
        let root: Value = serde_json::from_str(json)
            .ok()
            .filter(Value::is_object)
            .ok_or(StoreError::Invalid("legacy portfolio must be a JSON object"))?;
        let mut skipped = 0;
        let mut data = PortfolioData {
            manual_transactions: lenient_list(&root, "manualTransactions", &mut skipped),
            savings_goals: lenient_list(&root, "savingsGoals", &mut skipped),
            ..PortfolioData::default()
        };
        if let Some(quotes) = root.get("stockLtp").and_then(Value::as_object) {
            for (symbol, quote) in quotes {
                let price = quote.as_f64().or_else(|| quote.get("price").and_then(Value::as_f64));
                let at = quote.get("updatedAtMs").and_then(Value::as_i64).unwrap_or(now_ms);
                match price {
                    Some(price) => {
                        data.stock_ltp.insert(
                            symbol.clone(),
                            StockLtp {
                                price,
                                updated_at_ms: at,
                            },
                        );
                    }
                    None => skipped += 1,
                }
            }
        }
        if let Some(overrides) = root.get("txnOverrides").and_then(Value::as_object) {
            for (id, value) in overrides {
                match serde_json::from_value(value.clone()) {
                    Ok(value) => {
                        data.txn_overrides.insert(id.clone(), value);
                    }
                    Err(_) => skipped += 1,
                }
            }
        }
        data.epf_balance = root.get("epfBalance").and_then(Value::as_f64);
        let tx = write_tx(&mut self.conn)?;
        data.stock_trades = legacy_trades(&tx, &root, &mut skipped)?;
        // Overrides of SMS transactions ("sms-<id>") keep their id when that message is stored here.
        let mut message_ids: HashMap<_, _> = data.stock_trades.iter()
            .filter_map(|trade| trade.source_sms_id.map(|id| (id, id)))
            .collect();
        let mut unknown = Vec::new();
        for id in data.txn_overrides.keys() {
            let Some(rest) = id.strip_prefix("sms-") else {
                continue;
            };
            match rest.parse::<i64>() {
                Ok(message) if row_exists(&tx, message)? => {
                    message_ids.insert(message, message);
                }
                _ => unknown.push(id.clone()),
            }
        }
        for id in &unknown {
            data.txn_overrides.remove(id);
        }
        skipped += unknown.len();
        let mut report = merge_portfolio(&tx, &data, &message_ids, true)?;
        tx.commit()?;
        report.skipped += skipped;
        Ok(report)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyTrade {
    #[serde(flatten)]
    trade: StockTrade,
    source_message_id: Option<Value>,
    raw_sms_hash: Option<Value>,
}

fn parse_message_id(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_str()?.trim().parse().ok())
        .filter(|&id| id > 0)
}

fn legacy_trades(
    conn: &Connection,
    root: &Value,
    skipped: &mut usize,
) -> Result<Vec<StockTrade>> {
    let mut trades = Vec::new();
    for legacy in lenient_list::<LegacyTrade>(root, "stockTrades", skipped) {
        let mut trade = legacy.trade;
        let is_sms = trade.source == TradeSource::Sms
            || trade.source_sms_id.is_some()
            || legacy.source_message_id.as_ref().is_some_and(|v| !v.is_null())
            || legacy.raw_sms_hash.as_ref().is_some_and(|v| !v.is_null())
            || has_sms_trade_id(&trade.id);
        if is_sms {
            let candidates = [
                trade.source_sms_id.filter(|&id| id > 0),
                legacy.source_message_id.as_ref().and_then(parse_message_id),
                encoded_sms_trade_id(&trade.id),
            ];
            let mut resolved = None;
            for candidate in candidates.into_iter().flatten() {
                if row_exists(conn, candidate)? {
                    resolved = Some(candidate);
                    break;
                }
            }
            trade.source = TradeSource::Sms;
            trade.source_sms_id = resolved;
            // A retained legacy trade can have the same ID as a different rebuilt trade.
            if has_sms_trade_id(&trade.id) {
                trade.id.replace_range(..4, "st-");
            }
            if let Some(id) = trade.source_sms_id
                && legacy_trade_is_replaced(&trade, &trades_for_sms(conn, id)?)
            {
                continue;
            }
            trades.push(trade);
        } else {
            trade.source = TradeSource::Manual;
            trade.source_sms_id = None;
            trade.source_body = None;
            trade.hidden = false;
            trades.push(trade);
        }
    }
    Ok(trades)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sms_types::stocks::StockExchange;

    #[test]
    fn trade_digest_is_pinned_and_derived_id_is_bounded() {
        let trade = StockTrade {
            id: format!("sms-trd-42-{}", "A".repeat(250)),
            symbol: "infy".into(),
            company_name: Some("Infosys Limited".into()),
            exchange: StockExchange::Nse,
            side: TradeSide::Buy,
            quantity: 5.0,
            price: 1500.0,
            fees: 12.5,
            timestamp_ms: 1_795_336_200_001,
            broker: Some("Zerodha".into()),
            note: Some("fixed note".into()),
            source: TradeSource::Sms,
            source_sms_id: Some(42),
            source_body: Some("BOUGHT 5 INFY".into()),
            hidden: true,
        };
        let digest = trade_digest(&trade);
        let mut same_id_variant = trade.clone();
        same_id_variant.hidden = false;
        same_id_variant.symbol = "INFY".into();
        assert_eq!(digest, trade_digest(&same_id_variant));
        let mut other_id = same_id_variant;
        other_id.id = "other-id".into();
        assert_ne!(digest, trade_digest(&other_id));
        assert_eq!(digest, "9b3388946998befe142a2011af4b17f6");
        let derived = derived_trade_id(&trade);
        assert!(derived.starts_with("st-trd-42-"));
        assert!(derived.len() <= 256);
        assert!(id_valid(&derived));
    }
}
