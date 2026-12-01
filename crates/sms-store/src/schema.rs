//! Schema v1 (ARCHITECTURE §4). Superset columns: `ins_seq` (insertion order =
//! TS array order, used as the stable-sort tie-breaker), `sender_lc` (JS
//! `toLowerCase()` of sender, for blocked/ingest matching), `search_extra`
//! (OTP code, merchant, payment method, reference, reminder reference — the
//! non-body parts of the TS search haystack), `archived_threads`.

pub const SCHEMA_V1: &str = r#"
CREATE TABLE messages (
    id INTEGER PRIMARY KEY,
    ins_seq INTEGER NOT NULL UNIQUE,
    provider_id INTEGER UNIQUE,
    provider_kind TEXT,
    thread_id INTEGER NOT NULL,
    sender TEXT NOT NULL,
    sender_lc TEXT NOT NULL,
    contact_name TEXT,
    body TEXT NOT NULL,
    ts_ms INTEGER NOT NULL,
    is_known_contact INTEGER NOT NULL,
    is_outgoing INTEGER NOT NULL,
    sim_slot INTEGER NOT NULL,
    sub_id INTEGER,
    is_read INTEGER,
    is_starred INTEGER,
    protocol TEXT,
    rcs_status TEXT,
    rcs_card_json TEXT,
    category TEXT NOT NULL,
    confidence REAL NOT NULL,
    reason TEXT NOT NULL,
    scores_json TEXT NOT NULL,
    sender_kind_json TEXT NOT NULL,
    otp_json TEXT,
    txn_json TEXT,
    reminder_json TEXT,
    search_extra TEXT NOT NULL DEFAULT '',
    lang TEXT,
    send_status TEXT
);
CREATE INDEX idx_messages_thread ON messages(thread_id, ts_ms DESC, ins_seq DESC);
CREATE INDEX idx_messages_category ON messages(category, ts_ms DESC);
CREATE INDEX idx_messages_ts ON messages(ts_ms DESC, id DESC);
CREATE INDEX idx_messages_sender_lc ON messages(sender_lc);

CREATE TABLE threads (
    thread_id INTEGER PRIMARY KEY,
    latest_ts INTEGER NOT NULL,
    latest_msg_id INTEGER NOT NULL,
    sender TEXT NOT NULL,
    sender_lc TEXT NOT NULL,
    display_name TEXT NOT NULL,
    sender_kind_json TEXT NOT NULL,
    category TEXT NOT NULL,
    confidence REAL NOT NULL,
    scores_json TEXT NOT NULL,
    reason TEXT NOT NULL,
    unread INTEGER NOT NULL,
    has_starred INTEGER NOT NULL,
    is_archived INTEGER NOT NULL,
    is_blocked INTEGER NOT NULL,
    sim_slot INTEGER NOT NULL,
    is_rcs INTEGER NOT NULL,
    msg_count INTEGER NOT NULL
);
CREATE INDEX idx_threads_page ON threads(latest_ts DESC, thread_id DESC);

CREATE TABLE transactions (
    msg_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
    ts_ms INTEGER NOT NULL,
    amount REAL NOT NULL,
    direction TEXT NOT NULL,
    method TEXT NOT NULL,
    last4 TEXT,
    merchant TEXT,
    ref_id TEXT,
    balance REAL,
    budget_category TEXT NOT NULL
);
CREATE INDEX idx_transactions_ts ON transactions(ts_ms DESC);

CREATE TABLE reminders_done (msg_id INTEGER PRIMARY KEY);
CREATE TABLE blocked_senders (sender TEXT PRIMARY KEY);
CREATE TABLE archived_threads (thread_id INTEGER PRIMARY KEY);
CREATE TABLE settings (key TEXT PRIMARY KEY, json TEXT NOT NULL);
CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);

CREATE VIRTUAL TABLE messages_fts USING fts5(
    body, search_extra,
    content='messages', content_rowid='id', tokenize='trigram'
);
CREATE TRIGGER messages_ai AFTER INSERT ON messages BEGIN
    INSERT INTO messages_fts(rowid, body, search_extra) VALUES (new.id, new.body, new.search_extra);
END;
CREATE TRIGGER messages_ad AFTER DELETE ON messages BEGIN
    INSERT INTO messages_fts(messages_fts, rowid, body, search_extra)
        VALUES ('delete', old.id, old.body, old.search_extra);
END;
CREATE TRIGGER messages_au AFTER UPDATE OF body, search_extra ON messages BEGIN
    INSERT INTO messages_fts(messages_fts, rowid, body, search_extra)
        VALUES ('delete', old.id, old.body, old.search_extra);
    INSERT INTO messages_fts(rowid, body, search_extra) VALUES (new.id, new.body, new.search_extra);
END;
"#;

/// Schema v2 (R2/R3 review):
/// - `id_alloc`: monotonic high-water marks for message and thread ids, so
///   a deleted id is never handed out again (a stale notification action or
///   send callback can never address a newer message/thread). Explicit-id
///   inserts (backup restore, seed) raise the mark too.
/// - `send_attempts` / `send_part_results`: one row per radio hand-off with
///   its provider binding (set once) and the persisted per-part sent /
///   delivery outcomes the message's `send_status` is derived from.
/// - `provider_tombstones`: provider ids of rows deleted locally, so the
///   provider replay in reconciliation never resurrects them.
pub const SCHEMA_V2: &str = r#"
CREATE TABLE id_alloc (name TEXT PRIMARY KEY, next INTEGER NOT NULL);
CREATE TABLE send_attempts (
    attempt_id INTEGER PRIMARY KEY AUTOINCREMENT,
    msg_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    parts INTEGER NOT NULL,
    provider_id INTEGER,
    created_ms INTEGER NOT NULL
);
CREATE INDEX idx_send_attempts_msg ON send_attempts(msg_id);
CREATE TABLE send_part_results (
    attempt_id INTEGER NOT NULL REFERENCES send_attempts(attempt_id) ON DELETE CASCADE,
    part INTEGER NOT NULL,
    kind TEXT NOT NULL,
    outcome TEXT NOT NULL,
    PRIMARY KEY (attempt_id, part, kind)
);
CREATE TABLE provider_tombstones (provider_id INTEGER PRIMARY KEY);
CREATE TRIGGER messages_tombstone AFTER DELETE ON messages
    WHEN old.provider_id IS NOT NULL BEGIN
    INSERT OR IGNORE INTO provider_tombstones(provider_id) VALUES (old.provider_id);
END;
-- Provider rows at or below this id predate tombstones (v1 deletions were
-- not recorded), so the reconcile replay never considers them.
INSERT OR REPLACE INTO meta(key, value)
    SELECT 'provider_replay_floor', CAST(COALESCE(MAX(provider_id), 0) AS TEXT) FROM messages;
"#;

/// Schema v3 (S15, MMS receive):
/// - `messages.mms_id`: the `content://mms` `_id` of a received MMS. A
///   separate column from `provider_id` (SMS `_id`), so the two provider id
///   namespaces never collide; unique when set.
/// - `mms_parts`: non-text parts of an MMS (text parts are the message
///   body). `kind` = `image` (bytes kept, magic-byte checked, downscaled
///   `thumb` added by the platform) or `unsupported` (metadata only; the
///   provider keeps the original). Deleted with the message (FK cascade).
/// - `mms_pending`: one row per M-Notification.ind transaction: download
///   location, attempts, expiry and state, so retries survive process death
///   and a repeated WAP push never creates a second message.
pub const SCHEMA_V3: &str = r#"
ALTER TABLE messages ADD COLUMN mms_id INTEGER;
CREATE UNIQUE INDEX idx_messages_mms_id ON messages(mms_id) WHERE mms_id IS NOT NULL;
CREATE TABLE mms_parts (
    part_id INTEGER PRIMARY KEY AUTOINCREMENT,
    msg_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('image', 'unsupported')),
    content_type TEXT NOT NULL,
    name TEXT,
    size INTEGER NOT NULL,
    data BLOB,
    thumb BLOB,
    UNIQUE (msg_id, seq)
);
CREATE TABLE mms_pending (
    pending_id INTEGER PRIMARY KEY AUTOINCREMENT,
    transaction_id TEXT NOT NULL UNIQUE,
    location TEXT NOT NULL,
    sender TEXT,
    sub_id INTEGER,
    sim_slot INTEGER NOT NULL,
    received_ms INTEGER NOT NULL,
    expiry_ms INTEGER,
    attempts INTEGER NOT NULL DEFAULT 0,
    state TEXT NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'done', 'failed')),
    msg_id INTEGER
);
"#;

/// Schema v4 (R4 review):
/// - `send_attempts.handoff`: 0 while the platform is handing an attempt to
///   the radio (between `begin_send_attempt` and `end_send_handoff`). A
///   message with an open hand-off cannot be deleted, so a delete can no
///   longer cascade the attempt away mid hand-off. Existing attempts are
///   finished (1).
/// - [`repair_v4`]: legacy in-flight sends become `indeterminate`, id
///   high-water marks are seeded and saturated ids renumbered.
pub const SCHEMA_V4: &str = r#"
ALTER TABLE send_attempts ADD COLUMN handoff INTEGER NOT NULL DEFAULT 1;
"#;

/// Data part of the v4 migration (inside the migration transaction):
/// - a `sending` row with no send attempt was in flight under v1, whose
///   callbacks carried no attempt id and are now ignored: it moves to the
///   explicit `indeterminate` state (never resent);
/// - message and thread id marks are seeded from the stored maxima and
///   saturated ids renumbered ([`crate::ids::repair_for_v4`]).
pub(crate) fn repair_v4(tx: &rusqlite::Transaction<'_>) -> Result<(), crate::StoreError> {
    tx.execute_batch(
        "UPDATE messages SET send_status = 'indeterminate'
         WHERE is_outgoing = 1 AND send_status = 'sending'
           AND NOT EXISTS (SELECT 1 FROM send_attempts a WHERE a.msg_id = messages.id);
         PRAGMA defer_foreign_keys = ON;",
    )?;
    crate::ids::repair_for_v4(tx, crate::ids::IdKind::Message)?;
    crate::ids::repair_for_v4(tx, crate::ids::IdKind::Thread)?;
    Ok(())
}

/// Schema v7 (R5 #5-#7):
/// - `mms_pending` deduplicates per (transaction id, content location,
///   subscription): OMA scopes the transaction id to one notification
///   exchange, so two SIMs (or a reused id) are separate downloads.
/// - `mms_pending.inflight_ms`: when the running download attempt started;
///   maintenance never finalizes an attempt that is still in flight.
/// - `mms_parts.display_ok`: set when the platform thumbnailer validated the
///   image (dimension cap); only such images are ever served to the UI.
pub const SCHEMA_V7: &str = r#"
CREATE TABLE mms_pending_v7 (
    pending_id INTEGER PRIMARY KEY AUTOINCREMENT,
    transaction_id TEXT NOT NULL,
    location TEXT NOT NULL,
    sender TEXT,
    sub_id INTEGER,
    sim_slot INTEGER NOT NULL,
    received_ms INTEGER NOT NULL,
    expiry_ms INTEGER,
    attempts INTEGER NOT NULL DEFAULT 0,
    state TEXT NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'done', 'failed')),
    msg_id INTEGER,
    inflight_ms INTEGER
);
INSERT INTO mms_pending_v7 (pending_id, transaction_id, location, sender, sub_id, sim_slot,
    received_ms, expiry_ms, attempts, state, msg_id)
    SELECT pending_id, transaction_id, location, sender, sub_id, sim_slot,
        received_ms, expiry_ms, attempts, state, msg_id FROM mms_pending;
DROP TABLE mms_pending;
ALTER TABLE mms_pending_v7 RENAME TO mms_pending;
CREATE UNIQUE INDEX idx_mms_pending_identity
    ON mms_pending(transaction_id, location, COALESCE(sub_id, -1));
ALTER TABLE mms_parts ADD COLUMN display_ok INTEGER NOT NULL DEFAULT 0;
UPDATE mms_parts SET display_ok = 1 WHERE thumb IS NOT NULL;
"#;

/// Schema v11: a deleted broker SMS keeps its trade (`ON DELETE SET NULL` instead of CASCADE, so the
/// portfolio history is not silently rewritten) and a trade parsed from an SMS can be hidden by the user.
pub const SCHEMA_V11: &str = r#"
CREATE TABLE stock_trades_v11 (
    id TEXT PRIMARY KEY NOT NULL,
    symbol TEXT NOT NULL,
    company_name TEXT,
    exchange TEXT NOT NULL,
    side TEXT NOT NULL,
    quantity REAL NOT NULL,
    price_per_share REAL NOT NULL,
    gross_value REAL GENERATED ALWAYS AS (CASE side WHEN 'DIVIDEND' THEN price_per_share ELSE quantity * price_per_share END) VIRTUAL,
    charges REAL NOT NULL,
    broker TEXT,
    timestamp_ms INTEGER NOT NULL,
    source TEXT NOT NULL,
    source_sms_id INTEGER REFERENCES messages(id) ON DELETE SET NULL,
    raw_sms TEXT,
    note TEXT,
    hidden INTEGER NOT NULL DEFAULT 0
);
INSERT INTO stock_trades_v11 (id, symbol, company_name, exchange, side, quantity, price_per_share,
    charges, broker, timestamp_ms, source, source_sms_id, raw_sms, note)
    SELECT id, symbol, company_name, exchange, side, quantity, price_per_share,
        charges, broker, timestamp_ms, source, source_sms_id, raw_sms, note FROM stock_trades;
DROP TABLE stock_trades;
ALTER TABLE stock_trades_v11 RENAME TO stock_trades;
CREATE INDEX stock_trades_sms ON stock_trades(source_sms_id);
"#;

/// Schema v12: threads the user moved to the vault. They stay in the database but are hidden from the
/// inbox, search, counts, OTP and reminder lists until moved back (no flag on `threads`, so a new
/// message cannot bring the thread back into view).
pub const SCHEMA_V12: &str = "CREATE TABLE IF NOT EXISTS vault_threads (thread_id INTEGER PRIMARY KEY);";

pub const SCHEMA_V10: &str = r#"
CREATE TABLE stock_trades (
    id TEXT PRIMARY KEY NOT NULL,
    symbol TEXT NOT NULL,
    company_name TEXT,
    exchange TEXT NOT NULL,
    side TEXT NOT NULL,
    quantity REAL NOT NULL,
    price_per_share REAL NOT NULL,
    gross_value REAL GENERATED ALWAYS AS (CASE side WHEN 'DIVIDEND' THEN price_per_share ELSE quantity * price_per_share END) VIRTUAL,
    charges REAL NOT NULL,
    broker TEXT,
    timestamp_ms INTEGER NOT NULL,
    source TEXT NOT NULL,
    source_sms_id INTEGER REFERENCES messages(id) ON DELETE CASCADE,
    raw_sms TEXT,
    note TEXT
);
CREATE INDEX stock_trades_sms ON stock_trades(source_sms_id);
CREATE TABLE stock_ltp (
    symbol TEXT PRIMARY KEY NOT NULL,
    price REAL NOT NULL,
    updated_at_ms INTEGER NOT NULL
);
CREATE TABLE manual_transactions (
    id TEXT PRIMARY KEY NOT NULL,
    direction TEXT NOT NULL,
    amount REAL NOT NULL,
    category TEXT NOT NULL,
    note TEXT NOT NULL,
    date_iso TEXT,
    timestamp_ms INTEGER NOT NULL,
    payment_method TEXT
);
CREATE TABLE txn_overrides (
    id TEXT PRIMARY KEY NOT NULL,
    category TEXT,
    subcategory TEXT,
    note TEXT,
    flagged INTEGER
);
CREATE TABLE savings_goals (
    id TEXT PRIMARY KEY NOT NULL,
    title TEXT NOT NULL,
    nickname TEXT NOT NULL,
    target_amount REAL NOT NULL,
    saved_amount REAL NOT NULL,
    start_date TEXT NOT NULL,
    target_date TEXT NOT NULL
);
"#;

pub const SCHEMA_V14: &str = r#"
ALTER TABLE messages ADD COLUMN vault_record TEXT;
ALTER TABLE messages ADD COLUMN vault_origin_msg INTEGER;
ALTER TABLE messages ADD COLUMN vault_origin_thread INTEGER;
ALTER TABLE mms_parts ADD COLUMN vault_record TEXT;
ALTER TABLE mms_parts ADD COLUMN vault_thumb TEXT;
CREATE TABLE vault_keys (
    public BLOB PRIMARY KEY NOT NULL,
    wrapped_private BLOB NOT NULL,
    wrapped_data_key TEXT,
    active INTEGER NOT NULL DEFAULT 0 CHECK (active IN (0, 1))
);
CREATE UNIQUE INDEX vault_active_key ON vault_keys(active) WHERE active = 1;
CREATE INDEX vault_messages ON messages(thread_id, id) WHERE vault_record IS NOT NULL;

CREATE TABLE IF NOT EXISTS native_receipts (
    id INTEGER PRIMARY KEY,
    message_id INTEGER NOT NULL,
    source TEXT,
    notification_id TEXT UNIQUE,
    sms_fingerprint TEXT,
    provider_id INTEGER,
    received_ms INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS native_receipts_sms ON native_receipts(sms_fingerprint);
DELETE FROM native_receipts WHERE message_id NOT IN (SELECT id FROM messages)
    AND (notification_id NOT LIKE 'v2:%' OR sms_fingerprint NOT LIKE 'v2:%');

INSERT INTO messages_fts(messages_fts, rank) VALUES ('secure-delete', 1);
INSERT INTO messages_fts(messages_fts) VALUES ('rebuild');
DROP TRIGGER messages_ai;
DROP TRIGGER messages_ad;
DROP TRIGGER messages_au;
CREATE TRIGGER messages_ai AFTER INSERT ON messages
WHEN new.vault_record IS NULL BEGIN
    INSERT INTO messages_fts(rowid, body, search_extra) VALUES (new.id, new.body, new.search_extra);
END;
CREATE TRIGGER messages_ad AFTER DELETE ON messages
WHEN old.vault_record IS NULL BEGIN
    INSERT INTO messages_fts(messages_fts, rowid, body, search_extra)
        VALUES ('delete', old.id, old.body, old.search_extra);
END;
CREATE TRIGGER messages_au AFTER UPDATE OF body, search_extra, vault_record ON messages BEGIN
    INSERT INTO messages_fts(messages_fts, rowid, body, search_extra)
        SELECT 'delete', old.id, old.body, old.search_extra WHERE old.vault_record IS NULL;
    INSERT INTO messages_fts(rowid, body, search_extra)
        SELECT new.id, new.body, new.search_extra WHERE new.vault_record IS NULL;
END;
"#;

pub const SCHEMA_V18: &str = r#"
CREATE TABLE IF NOT EXISTS vault_unlinked_trades (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    sealed INTEGER NOT NULL CHECK (sealed IN (0, 1)),
    payload TEXT NOT NULL
);
"#;
