use rusqlite::{Connection, Transaction, params};
use serde::Deserialize;
use sms_crypto::message_vault::Key;
use sms_engine::stocks::parse_stock_sms;
use sms_types::stocks::{StockTrade, TradeSource};

use crate::{Result, portfolio::legacy_trade_rows, vault};

#[derive(Deserialize)]
pub(crate) struct LegacyTrade {
    #[serde(flatten)]
    pub trade: StockTrade,
    #[serde(default)]
    pub sender: Option<String>,
}

// The old importer discarded source IDs and, in v15, the raw SMS. User-created
// trades have a trd- ID. Older rows without that ID can still match by execution.
pub(crate) const UNLINKED: &str =
    "source = 'manual' AND source_sms_id IS NULL AND (raw_sms IS NOT NULL OR id NOT LIKE 'trd-%')";
pub(crate) const SEALED_AT_TRADE_TIME: &str =
    "EXISTS (SELECT 1 FROM messages WHERE ts_ms = stock_trades.timestamp_ms
             AND vault_record IS NOT NULL AND is_outgoing = 0)";
pub(crate) const PENDING: &str = "EXISTS (SELECT 1 FROM meta WHERE key = 'legacy_vault_trades')";
pub(crate) const REPAIR_KEY: &str = "legacy_vault_trades";

fn same_execution(trade: &StockTrade, other: &StockTrade) -> bool {
    trade.symbol.eq_ignore_ascii_case(&other.symbol)
        && trade.side == other.side
        && trade.quantity == other.quantity
        && trade.price == other.price
}

fn evidence(legacy: &LegacyTrade, id: i64, sender: &str, time: i64, body: Option<&str>) -> u8 {
    let trade = &legacy.trade;
    let same_time = time == trade.timestamp_ms;
    let raw = trade
        .source_body
        .as_deref()
        .map(sms_types::js::trim)
        .filter(|s| !s.is_empty());
    // Comparing the exact normalized SMS establishes the same identity as hashing it.
    let same_raw = raw.is_some_and(|raw| body.is_some_and(|body| sms_types::js::trim(body) == raw));
    if trade.source_sms_id == Some(id) && (raw.is_none() || same_raw || same_time && body.is_none())
    {
        4
    } else if same_raw && same_time {
        3
    } else if same_raw {
        2
    } else if same_time
        && body
            .and_then(|body| parse_stock_sms(body, sender, time, Some(id)))
            .is_some_and(|parsed| {
                same_execution(trade, &parsed)
                    && (legacy.sender.is_some()
                        || trade.broker.is_none()
                        || trade.broker == parsed.broker)
            })
    {
        1
    } else {
        0
    }
}

fn match_message(
    conn: &Connection,
    legacy: &LegacyTrade,
    key: Option<&Key>,
) -> Result<(Option<i64>, bool)> {
    let trade = &legacy.trade;
    let raw = trade
        .source_body
        .as_deref()
        .map(sms_types::js::trim)
        .filter(|s| !s.is_empty());
    let mut stmt = conn.prepare_cached(
        "WITH candidates AS (
             SELECT id FROM messages WHERE id = ?1 OR ts_ms = ?2
             UNION SELECT id FROM messages WHERE ?3 IS NOT NULL AND trim(body) = ?3
         ) SELECT id, sender, ts_ms, body, vault_record IS NOT NULL
           FROM candidates JOIN messages USING (id) WHERE is_outgoing = 0",
    )?;
    let mut best = None;
    let mut rank = 0;
    let mut unreadable = false;
    let mut rows = stmt.query(params![trade.source_sms_id, trade.timestamp_ms, raw])?;
    while let Some(row) = rows.next()? {
        let (id, sender, timestamp) = (row.get(0)?, row.get::<_, String>(1)?, row.get(2)?);
        let sealed: bool = row.get(4)?;
        if legacy
            .sender
            .as_ref()
            .is_some_and(|s| !s.eq_ignore_ascii_case(&sender))
        {
            continue;
        }
        let body = if sealed {
            key.map(|key| vault::repair_message_body(conn, id, key))
                .transpose()?
                .flatten()
        } else {
            Some(row.get::<_, String>(3)?)
        };
        unreadable |= sealed && body.is_none();
        let candidate = evidence(legacy, id, &sender, timestamp, body.as_deref());
        if candidate > rank {
            best = Some(id);
            rank = candidate;
        } else if candidate == rank && candidate != 0 {
            best = None;
        }
    }
    Ok((best, unreadable))
}

pub(crate) fn repair_links(tx: &Connection, key: Option<&Key>) -> Result<bool> {
    let mut incomplete = false;
    for trade in legacy_trade_rows(tx, key.is_some())? {
        let legacy = LegacyTrade {
            trade,
            sender: None,
        };
        let (id, unreadable) = match_message(tx, &legacy, key)?;
        if unreadable {
            incomplete = true;
        } else if let Some(id) = id {
            link_row(tx, &legacy.trade, id)?;
        }
    }
    Ok(incomplete)
}

pub(crate) fn link_row(conn: &Connection, trade: &StockTrade, message_id: i64) -> Result<()> {
    conn.execute(
        "UPDATE stock_trades SET source = 'sms', source_sms_id = ?1
         WHERE id = ?2 AND source_sms_id IS NULL AND symbol = ?3 AND timestamp_ms = ?4
           AND quantity = ?5 AND price_per_share = ?6 AND side = ?7",
        params![
            message_id,
            trade.id,
            trade.symbol.to_ascii_uppercase(),
            trade.timestamp_ms,
            trade.quantity,
            trade.price,
            crate::ingest::enum_str(&trade.side)
        ],
    )?;
    Ok(())
}

pub(crate) fn migrate(tx: &Transaction<'_>) -> Result<()> {
    repair_links(tx, None)?;
    tx.execute(
        &format!("INSERT INTO meta(key, value) SELECT 'legacy_vault_trades', 'pending'
                  WHERE EXISTS (SELECT 1 FROM stock_trades WHERE {UNLINKED} AND {SEALED_AT_TRADE_TIME})"),
        [],
    )?;
    Ok(())
}

pub(crate) fn prepare_import(conn: &Connection, legacy: LegacyTrade) -> Result<StockTrade> {
    let source = if legacy.trade.source == TradeSource::Sms || legacy.trade.source_sms_id.is_some()
    {
        match_message(conn, &legacy, None)?.0
    } else {
        None
    };
    let mut trade = legacy.trade;
    trade.source_sms_id = source;
    if source.is_some() {
        trade.source = TradeSource::Sms;
    } else {
        trade.source = TradeSource::Manual;
        trade.source_body = None;
        trade.hidden = false;
    }
    Ok(trade)
}
