//! Forward-only migrations keyed by `PRAGMA user_version`.

use rusqlite::{Connection, Transaction};

use crate::{StoreError, schema};

enum Step {
    Sql(&'static str),
    /// SQL followed by a Rust data repair, in the same transaction.
    SqlThen(&'static str, fn(&Transaction<'_>) -> Result<(), StoreError>),
}

/// Ordered migrations; index i migrates user_version i → i+1.
const MIGRATIONS: &[Step] = &[
    Step::Sql(schema::SCHEMA_V1),
    Step::Sql(schema::SCHEMA_V2),
    Step::Sql(schema::SCHEMA_V3),
    Step::SqlThen(schema::SCHEMA_V4, schema::repair_v4),
    // v5–v8 were successive parser repairs. v9 supersedes them in the same transaction.
    Step::Sql("SELECT 1;"),
    Step::Sql("SELECT 1;"),
    Step::Sql(schema::SCHEMA_V7),
    Step::Sql("SELECT 1;"),
    // v9 and v10 only add structure; v11 runs the single re-analysis and trade backfill for all of them.
    Step::Sql(
        "ALTER TABLE threads ADD COLUMN inbox_tab TEXT NOT NULL DEFAULT 'Promotion';
         CREATE INDEX idx_threads_inbox_tab ON threads(inbox_tab, sim_slot, latest_ts DESC);",
    ),
    Step::Sql(schema::SCHEMA_V10),
    Step::SqlThen(schema::SCHEMA_V11, repair_v11),
    Step::Sql(schema::SCHEMA_V12),
    // v13: engine fix round 2 (service/finance tabs, card repayments, autopay and due reminders,
    // delivery OTPs) re-analyzes every stored message with the current rules.
    Step::SqlThen("SELECT 1;", repair_v13),
    Step::Sql(schema::SCHEMA_V14),
    Step::SqlThen(
        "ALTER TABLE messages ADD COLUMN vault_trades TEXT;",
        crate::vault::seal_legacy_trades,
    ),
    Step::Sql("SELECT 1;"), // v16's link repair is superseded by v17.
    Step::SqlThen("SELECT 1;", remove_legacy_sms_trades),
];

fn remove_legacy_sms_trades(tx: &Transaction<'_>) -> Result<(), StoreError> {
    // Native ingest uses sms-trd-/sms-div-. Older st- imports could keep the
    // raw SMS after changing the source to manual.
    let removed = tx.execute(
        "DELETE FROM stock_trades
         WHERE id NOT GLOB 'sms-trd-*' AND id NOT GLOB 'sms-div-*'
           AND (source = 'sms' OR source_sms_id IS NOT NULL
                OR (raw_sms IS NOT NULL AND id GLOB 'st-*'))",
        [],
    )?;
    let scrubbed = tx.execute(
        "UPDATE messages SET vault_trades = json_remove(vault_trades, '$.legacyTradeCiphertext')
         WHERE json_type(vault_trades, '$.legacyTradeCiphertext') IS NOT NULL",
        [],
    )?;
    tx.execute("DELETE FROM meta WHERE key = 'legacy_vault_trades'", [])?;
    if removed + scrubbed > 0 {
        crate::vault::mark_scrub_pending(tx)?;
    }
    Ok(())
}

/// Re-analyzes every message with the current rules (inbox tab, OTP, accounts) and rebuilds the
/// SMS-derived trades: earlier parsers kept rejected or marketing "buy" alerts. Trades are keyed by
/// message id and symbol, so the rebuild is deterministic; manual trades are untouched.
fn repair_v11(tx: &Transaction<'_>) -> Result<(), StoreError> {
    tx.execute("DELETE FROM stock_trades WHERE source_sms_id IS NOT NULL", [])?;
    crate::reanalyze::reanalyze_all(tx)?;
    crate::portfolio::backfill_stocks(tx)
}

fn repair_v13(tx: &Transaction<'_>) -> Result<(), StoreError> {
    crate::reanalyze::reanalyze_all(tx)?;
    Ok(())
}

pub const LATEST_VERSION: i64 = MIGRATIONS.len() as i64;

/// Applies pending migrations. `user_version` is read inside a `BEGIN
/// IMMEDIATE` transaction and all pending steps plus the version bump commit
/// under that same lock, so two simultaneous first opens cannot both decide to
/// run v0→v1 (the loser waits on `busy_timeout`, then sees the new version).
pub fn migrate(conn: &mut Connection) -> Result<(), StoreError> {
    let tx = crate::write_tx(conn)?;
    let current: i64 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if current > LATEST_VERSION {
        return Err(StoreError::FutureSchema(current));
    }
    for (i, step) in MIGRATIONS.iter().enumerate().skip(current as usize) {
        match step {
            Step::Sql(sql) => tx.execute_batch(sql)?,
            Step::SqlThen(sql, repair) => {
                tx.execute_batch(sql)?;
                repair(&tx)?;
            }
        }
        tx.pragma_update(None, "user_version", (i + 1) as i64)?;
    }
    tx.commit()?;
    Ok(())
}
