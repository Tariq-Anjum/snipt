use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sms_crypto::message_vault::{
    self as crypto, DropKey, Key, VaultArchive, VaultMessage, VaultPart, VaultRecord,
};
use sms_types::{ExtractedOtp, ExtractedReminder, ExtractedTransaction, ParsedSms, RawSms};
use sms_types::portfolio_data::PortfolioMergeReport;
use sms_types::stocks::{StockTrade, TradeSource};
use zeroize::Zeroizing;

use crate::{
    Result, Store, StoreError,
    portfolio::{
        encoded_sms_trade_id, has_sms_trade_id, legacy_trade_is_replaced, push_unique_trade,
        remap_trade, same_trade_details, save_trade, trades_for_sms, try_next_unique_trade_id,
        validate_trade,
    },
    query::{PARSED_COLS, RAW_COLS, parsed_from_row},
    threads::recompute_thread,
};

#[derive(Serialize, Deserialize)]
pub(crate) struct Content {
    pub body: String,
    pub card: Option<sms_types::RcsRichCard>,
    pub otp: Option<ExtractedOtp>,
    pub txn: Option<ExtractedTransaction>,
    reminder: Option<ExtractedReminder>,
    search_extra: String,
    raw_copies: Vec<(String, String)>,
}

impl Content {
    pub(crate) fn new(sms: &RawSms, a: &sms_engine::Analysis) -> Self {
        Self {
            body: sms.body.clone(),
            card: sms.rcs_rich_card.clone(),
            otp: a.otp.clone(),
            txn: a.transaction.clone(),
            reminder: a.reminder.clone(),
            search_extra: crate::ingest::search_extra(a),
            raw_copies: Vec::new(),
        }
    }

    fn reveal(self, row: &mut ParsedSms) {
        row.sms.body = self.body;
        row.sms.rcs_rich_card = self.card;
        row.otp = self.otp;
        row.transaction = self.txn;
        row.reminder = self.reminder;
    }
}

#[derive(Serialize, Deserialize)]
pub(crate) struct PartContent {
    pub name: Option<String>,
    pub image: Option<String>,
    pub thumb: Option<String>,
}

pub(crate) fn encode_image(bytes: &[u8]) -> String {
    B64.encode(bytes)
}

fn decode(s: &str) -> Result<Vec<u8>> {
    B64.decode(s).map_err(|_| crypto::VaultCipherError.into())
}

pub(crate) fn active_public(conn: &Connection) -> Result<Option<Key>> {
    Ok(conn
        .query_row("SELECT public FROM vault_keys WHERE active = 1", [], |r| {
            r.get(0)
        })
        .optional()?)
}

pub(crate) fn is_vaulted(conn: &Connection, thread: i64) -> Result<bool> {
    Ok(conn
        .prepare_cached("SELECT 1 FROM vault_threads WHERE thread_id = ?1")?
        .exists([thread])?)
}

pub(crate) fn write_public(conn: &Connection, thread: i64) -> Result<Option<Key>> {
    if !is_vaulted(conn, thread)? {
        return Ok(None);
    }
    active_public(conn)?.map(Some).ok_or(StoreError::Invalid(
        "Unlock the vault to finish setting up encrypted delivery",
    ))
}

fn read_drop_key(conn: &Connection, public: &Key) -> Result<DropKey> {
    Ok(conn.query_row(
        "SELECT wrapped_private, wrapped_data_key FROM vault_keys WHERE public = ?1",
        [public.as_slice()],
        |r| {
            Ok(DropKey {
                public: *public,
                wrapped_private: r.get(0)?,
                wrapped_data_key: r.get(1)?,
            })
        },
    )?)
}

fn add_key(conn: &Connection, key: &DropKey, active: bool) -> Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO vault_keys(public, wrapped_private, wrapped_data_key, active) VALUES (?1, ?2, ?3, ?4)",
        params![key.public.as_slice(), key.wrapped_private, key.wrapped_data_key, active],
    )?;
    Ok(())
}

fn aad(message: i64, thread: i64, part: Option<u32>) -> Vec<u8> {
    let mut aad = b"snipt/vault/record/v1".to_vec();
    aad.extend(message.to_be_bytes());
    aad.extend(thread.to_be_bytes());
    if let Some(seq) = part {
        aad.extend(seq.to_be_bytes());
    }
    aad
}

pub(crate) fn record(
    sms: &RawSms,
    part: Option<u32>,
    public: &Key,
    key: Option<&Key>,
    content: &impl Serialize,
) -> Result<String> {
    let mut record = VaultRecord {
        public: *public,
        message_id: sms.id,
        thread_id: sms.thread_id,
        drop_box: key.is_none(),
        ciphertext: String::new(),
        legacy_trade_ciphertext: None,
        legacy_trade_batches: Vec::new(),
    };
    seal_record(&mut record, &aad(sms.id, sms.thread_id, part), key, content)?;
    Ok(serde_json::to_string(&record)?)
}

fn seal_record(
    record: &mut VaultRecord,
    aad: &[u8],
    key: Option<&Key>,
    content: &impl Serialize,
) -> Result<()> {
    let data = Zeroizing::new(serde_json::to_vec(content)?);
    let sealed = match key {
        Some(key) => crypto::seal(key, aad, &data)?,
        None => crypto::drop_seal(&record.public, aad, &data)?,
    };
    record.drop_box = key.is_none();
    record.ciphertext = B64.encode(sealed);
    Ok(())
}

fn decrypt<T: DeserializeOwned>(
    conn: &Connection,
    record: &str,
    part: Option<u32>,
    key: &Key,
) -> Result<T> {
    let record: VaultRecord = serde_json::from_str(record)?;
    open_record(conn, &record, &aad(record.message_id, record.thread_id, part), key)
}

fn open_record<T: DeserializeOwned>(conn: &Connection, record: &VaultRecord, aad: &[u8], key: &Key) -> Result<T> {
    let drop_key = read_drop_key(conn, &record.public)?;
    let private = drop_key.open(key)?;
    let ciphertext = decode(&record.ciphertext)?;
    let plain = if record.drop_box {
        crypto::drop_open(&private, &record.public, aad, &ciphertext)?
    } else {
        crypto::open(key, aad, &ciphertext)?
    };
    Ok(serde_json::from_slice(&plain)?)
}

pub(crate) fn finance_only(txn: &ExtractedTransaction) -> ExtractedTransaction {
    ExtractedTransaction {
        amount: txn.amount,
        direction: txn.direction,
        kind: txn.kind,
        currency: if txn.currency == "INR" {
            "INR".into()
        } else {
            String::new()
        },
        payment_method: sms_types::PaymentMethod::SavingsAccount,
        account_last4: None,
        merchant_or_vpa: None,
        reference_id: None,
        available_balance: None,
        is_upi: false,
    }
}

pub(crate) fn day_bucket(ms: i64) -> i64 {
    ms.div_euclid(sms_types::time::DAY_MS) * sms_types::time::DAY_MS
}

fn unsealed_ids(conn: &Connection, thread: i64) -> Result<Vec<i64>> {
    Ok(conn
        .prepare_cached("SELECT id FROM messages WHERE thread_id = ?1 AND vault_record IS NULL")?
        .query_map([thread], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

fn message_origin(conn: &Connection, id: i64) -> Result<(i64, i64)> {
    Ok(conn.prepare_cached(
        "SELECT COALESCE(vault_origin_msg, id), COALESCE(vault_origin_thread, thread_id) FROM messages WHERE id = ?1",
    )?.query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))?)
}

fn check_origin(encrypted: &str, origin: (i64, i64)) -> Result<()> {
    let r: VaultRecord = serde_json::from_str(encrypted)?;
    if (r.message_id, r.thread_id) != origin {
        return Err(crypto::VaultCipherError.into());
    }
    Ok(())
}

fn message_record(conn: &Connection, id: i64) -> Result<Option<String>> {
    let record: Option<String> = conn
        .prepare_cached("SELECT vault_record FROM messages WHERE id = ?1")?
        .query_row([id], |r| r.get(0))
        .optional()?
        .flatten();
    if let Some(encrypted) = &record {
        check_origin(encrypted, message_origin(conn, id)?)?;
    }
    Ok(record)
}

pub(crate) fn needs_sealed_trade(conn: &Connection, id: i64, legacy: bool) -> Result<bool> {
    Ok(conn.prepare_cached(
        "SELECT 1 FROM messages m LEFT JOIN vault_threads v USING(thread_id)
         WHERE m.id = ?1 AND (m.vault_record IS NOT NULL OR (?2 AND v.thread_id IS NOT NULL))",
    )?.exists(params![id, legacy])?)
}

fn trade_aad(record: &VaultRecord) -> Vec<u8> {
    let mut bytes = aad(record.message_id, record.thread_id, None);
    bytes.extend(b"/trades");
    bytes
}

fn unlinked_trade_aad() -> &'static [u8] {
    b"snipt/vault/unlinked-trades/v1"
}

pub(crate) fn import_sealed_trades(conn: &Connection, id: i64, trades: &[StockTrade]) -> Result<()> {
    if conn.prepare_cached("SELECT 1 FROM messages WHERE id = ?1 AND vault_trades IS NOT NULL")?.exists([id])? {
        return import_sealed_legacy_trades(conn, id, trades);
    }
    let anchor = message_record(conn, id)?.ok_or(StoreError::Invalid("missing encrypted vault message"))?;
    save_sealed_trades(conn, id, serde_json::from_str(&anchor)?, trades, None)
}

pub(crate) fn import_unlinked_sms_trades(
    conn: &Connection,
    trades: &[StockTrade],
    report: &mut PortfolioMergeReport,
) -> Result<()> {
    let mut valid = Vec::new();
    for trade in trades {
        if validate_trade(trade).is_ok() {
            valid.push(trade.clone());
        } else {
            report.skipped += 1;
        }
    }
    if valid.is_empty() {
        return Ok(());
    }
    if let Some(public) = active_public(conn)? {
        let mut record = VaultRecord {
            public,
            message_id: 0,
            thread_id: 0,
            drop_box: true,
            ciphertext: String::new(),
            legacy_trade_ciphertext: None,
            legacy_trade_batches: Vec::new(),
        };
        seal_record(&mut record, unlinked_trade_aad(), None, &valid)?;
        conn.execute(
            "INSERT INTO vault_unlinked_trades(sealed, payload) VALUES (1, ?1)",
            [serde_json::to_string(&record)?],
        )?;
        report.imported += valid.len();
        return Ok(());
    }
    if conn
        .prepare_cached("SELECT 1 FROM vault_threads UNION ALL SELECT 1 FROM vault_keys LIMIT 1")?
        .exists([])?
    {
        return Err(StoreError::Invalid(
            "Unlock the vault to finish setting up encrypted delivery",
        ));
    }
    let mut existing = pending_unlinked_trades(conn)?;
    for mut trade in valid {
        if existing.iter().any(|e| e.id == trade.id) {
            if existing.iter().any(|e| same_trade_details(e, &trade)) {
                continue;
            }
            trade.id = try_next_unique_trade_id(&trade.id, |cand| {
                Ok(existing.iter().any(|e| e.id == cand))
            })?;
        }
        conn.execute(
            "INSERT INTO vault_unlinked_trades(sealed, payload) VALUES (0, ?1)",
            [serde_json::to_string(&trade)?],
        )?;
        existing.push(trade);
        report.pending += 1;
    }
    Ok(())
}

pub(crate) fn pending_unlinked_trades(conn: &Connection) -> Result<Vec<StockTrade>> {
    conn.prepare_cached("SELECT payload FROM vault_unlinked_trades WHERE sealed = 0 ORDER BY id")?
        .query_map([], |r| r.get::<_, String>(0))?
        .map(|row| Ok(serde_json::from_str(&row?)?))
        .collect()
}

pub(crate) fn import_sealed_legacy_trades(conn: &Connection, id: i64, trades: &[StockTrade]) -> Result<()> {
    let Some(mut record) = trades_record(conn, id)? else {
        return import_sealed_trades(conn, id, trades);
    };
    // An import while locked can write a batch but can only compare it after unlock.
    let mut aad = trade_aad(&record);
    aad.extend(b"/legacy");
    let data = Zeroizing::new(serde_json::to_vec(trades)?);
    let sealed = crypto::drop_seal(&record.public, &aad, &data)?;
    record.legacy_trade_batches.push(B64.encode(sealed));
    conn.execute("UPDATE messages SET vault_trades = ?2 WHERE id = ?1",
        params![id, serde_json::to_string(&record)?])?;
    Ok(())
}

fn save_sealed_trades(
    conn: &Connection,
    id: i64,
    mut record: VaultRecord,
    trades: &[StockTrade],
    key: Option<&Key>,
) -> Result<()> {
    let aad = trade_aad(&record);
    record.legacy_trade_ciphertext = None;
    record.legacy_trade_batches.clear();
    seal_record(&mut record, &aad, key, &trades)?;
    conn.execute("UPDATE messages SET vault_trades = ?2 WHERE id = ?1",
        params![id, serde_json::to_string(&record)?])?;
    Ok(())
}

pub(crate) fn ingest_trade(conn: &Connection, sms: &RawSms, a: &sms_engine::Analysis, public: Option<&Key>) -> Result<()> {
    if let Some(trade) = crate::portfolio::stock_from_sms(sms, a) {
        match public {
            Some(_) => import_sealed_trades(conn, sms.id, &[trade])?,
            None => { save_trade(conn, &trade, false)?; }
        }
    }
    Ok(())
}

pub(crate) fn seal_legacy_trades(tx: &Transaction<'_>) -> Result<()> {
    let ids: Vec<i64> = tx.prepare_cached(
        "SELECT DISTINCT m.id FROM messages m JOIN stock_trades t ON t.source_sms_id = m.id
         WHERE m.vault_record IS NOT NULL",
    )?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    for id in &ids {
        import_sealed_trades(tx, *id, &trades_for_sms(tx, *id)?)?;
        tx.execute("DELETE FROM stock_trades WHERE source_sms_id = ?1", [id])?;
    }
    if !ids.is_empty() {
        mark_scrub_pending(tx)?;
    }
    Ok(())
}

fn trades_record(conn: &Connection, id: i64) -> Result<Option<VaultRecord>> {
    let encrypted: Option<String> = conn.prepare_cached("SELECT vault_trades FROM messages WHERE id = ?1")?
        .query_row([id], |r| r.get(0)).optional()?.flatten();
    encrypted.map(|encrypted| {
        check_origin(&encrypted, message_origin(conn, id)?)?;
        Ok(serde_json::from_str(&encrypted)?)
    }).transpose()
}

fn open_trades(conn: &Connection, id: i64, record: &VaultRecord, key: &Key) -> Result<Vec<StockTrade>> {
    let mut aad = trade_aad(record);
    let mut trades: Vec<StockTrade> = open_record(conn, record, &aad, key)?;
    if record.legacy_trade_ciphertext.is_some() || !record.legacy_trade_batches.is_empty() {
        aad.extend(b"/legacy");
        let private = read_drop_key(conn, &record.public)?.open(key)?;
        for ciphertext in record.legacy_trade_ciphertext.iter().chain(&record.legacy_trade_batches) {
            let plain = crypto::drop_open(&private, &record.public, &aad, &decode(ciphertext)?)?;
            for trade in serde_json::from_slice::<Vec<StockTrade>>(&plain)? {
                push_unique_trade(&mut trades, trade);
            }
        }
    }
    for index in (0..trades.len()).rev() {
        let trade = &trades[index];
        if trade.source == TradeSource::Sms && !has_sms_trade_id(&trade.id)
            && legacy_trade_is_replaced(trade, &trades)
        {
            trades.remove(index);
        }
    }
    let legacy_content: Option<Content> = if trades.iter().any(|trade| trade.source_body.is_none()) {
        message_record(conn, id)?.map(|message| decrypt(conn, &message, None, key)).transpose()?
    } else {
        None
    };
    for trade in &mut trades {
        if let Some(content) = &legacy_content {
            trade.source_body.get_or_insert_with(|| content.raw_copies.iter()
                .find(|(id, _)| *id == trade.id).map_or(&content.body, |(_, raw)| raw).clone());
        }
        if trade.source_sms_id.is_some() {
            remap_trade(trade, id);
        }
    }
    Ok(trades)
}

pub(crate) fn hide_trade(conn: &Connection, trade_id: &str, hidden: bool, key: &Key) -> Result<()> {
    let id = encoded_sms_trade_id(trade_id);
    let mut stmt = conn.prepare_cached(
        "SELECT id FROM messages WHERE vault_trades IS NOT NULL AND (?1 IS NULL OR id = ?1)",
    )?;
    for candidate in stmt.query_map([id], |row| row.get::<_, i64>(0))? {
        let candidate = candidate?;
        let Some(record) = trades_record(conn, candidate)? else { continue };
        let mut trades = match open_trades(conn, candidate, &record, key) {
            Ok(trades) => trades,
            Err(StoreError::VaultCipher(_)) if id.is_none() => continue,
            Err(error) => return Err(error),
        };
        if let Some(trade) = trades.iter_mut().find(|trade| trade.id == trade_id) {
            trade.hidden = hidden;
            save_sealed_trades(conn, candidate, record, &trades, Some(key))?;
            return Ok(());
        }
    }
    if id.is_none() {
        let mut stmt = conn.prepare_cached(
            "SELECT id, payload FROM vault_unlinked_trades WHERE sealed = 1 ORDER BY id",
        )?;
        let rows: Vec<(i64, String)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (row_id, payload) in rows {
            let mut record: VaultRecord = serde_json::from_str(&payload)?;
            if record.message_id != 0 || record.thread_id != 0 {
                return Err(crypto::VaultCipherError.into());
            }
            let mut list: Vec<StockTrade> = match open_record(conn, &record, unlinked_trade_aad(), key) {
                Ok(list) => list,
                Err(StoreError::VaultCipher(_)) => continue,
                Err(error) => return Err(error),
            };
            let mut updated = false;
            for trade in &mut list {
                if trade.id == trade_id {
                    trade.hidden = hidden;
                    updated = true;
                }
            }
            if updated {
                seal_record(&mut record, unlinked_trade_aad(), Some(key), &list)?;
                conn.execute(
                    "UPDATE vault_unlinked_trades SET payload = ?2 WHERE id = ?1",
                    params![row_id, serde_json::to_string(&record)?],
                )?;
            }
        }
    }
    Ok(())
}

fn clear_legacy_receipts(conn: &Connection, id: i64) -> Result<()> {
    conn.execute(
        "UPDATE native_receipts SET
            notification_id = CASE WHEN notification_id LIKE 'v2:%' THEN notification_id END,
            sms_fingerprint = CASE WHEN sms_fingerprint LIKE 'v2:%' THEN sms_fingerprint END
         WHERE message_id = ?1",
        [id],
    )?;
    Ok(())
}

fn seal_message(tx: &Transaction<'_>, id: i64, public: &Key, key: Option<&Key>) -> Result<()> {
    let sql = format!("SELECT {RAW_COLS}, {PARSED_COLS}, search_extra FROM messages WHERE id = ?1");
    let (row, search_extra) = tx
        .prepare_cached(&sql)?
        .query_row([id], |r| Ok((parsed_from_row(r)?, r.get(22)?)))?;
    let content = Content {
        body: row.sms.body.clone(),
        card: row.sms.rcs_rich_card.clone(),
        otp: row.otp,
        txn: row.transaction,
        reminder: row.reminder,
        search_extra,
        raw_copies: Vec::new(),
    };
    let encrypted = record(&row.sms, None, public, key, &content)?;
    tx.execute(
        "UPDATE messages SET body = '', rcs_card_json = NULL, otp_json = NULL, reminder_json = NULL,
            txn_json = ?2, search_extra = '', vault_record = ?3 WHERE id = ?1",
        params![id, content.txn.as_ref().map(finance_only).map(|t| serde_json::to_string(&t)).transpose()?, encrypted],
    )?;
    tx.execute(
        "UPDATE transactions SET ts_ms = ?2, method = '', last4 = NULL, merchant = NULL, ref_id = NULL,
            balance = NULL, budget_category = 'Other' WHERE msg_id = ?1",
        params![id, day_bucket(row.sms.timestamp_ms)],
    )?;
    let trades = trades_for_sms(tx, id)?;
    if !trades.is_empty() {
        save_sealed_trades(tx, id, serde_json::from_str(&encrypted)?, &trades, key)?;
        tx.execute("DELETE FROM stock_trades WHERE source_sms_id = ?1", [id])?;
    }
    clear_legacy_receipts(tx, id)?;
    seal_parts(tx, &row.sms, public, key)
}

fn seal_parts(tx: &Transaction<'_>, sms: &RawSms, public: &Key, key: Option<&Key>) -> Result<()> {
    let mut stmt = tx.prepare_cached(
        "SELECT part_id, seq, name, data, thumb FROM mms_parts WHERE msg_id = ?1 AND vault_record IS NULL",
    )?;
    type Part = (i64, u32, Option<String>, Option<Vec<u8>>, Option<Vec<u8>>);
    let rows: Vec<Part> = stmt
        .query_map([sms.id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    for (id, seq, name, data, thumb) in rows {
        let content = PartContent {
            name,
            image: data.as_deref().map(encode_image),
            thumb: thumb.as_deref().map(encode_image),
        };
        let encrypted = record(sms, Some(seq), public, key, &content)?;
        tx.execute(
            "UPDATE mms_parts SET name = NULL, data = NULL, thumb = NULL, vault_record = ?2 WHERE part_id = ?1",
            params![id, encrypted],
        )?;
    }
    Ok(())
}

fn restore_message(tx: &Transaction<'_>, id: i64, key: &Key) -> Result<()> {
    let Some(encrypted) = message_record(tx, id)? else {
        return Ok(());
    };
    let content: Content = decrypt(tx, &encrypted, None, key)?;
    restore_parts(tx, id, key)?;
    if let Some(record) = trades_record(tx, id)? {
        for trade in open_trades(tx, id, &record, key)? {
            save_trade(tx, &trade, false)?;
        }
    }
    tx.execute(
        "UPDATE messages SET body = ?2, rcs_card_json = ?3, otp_json = ?4, txn_json = ?5, reminder_json = ?6,
            search_extra = ?7, vault_record = NULL, vault_origin_msg = NULL, vault_origin_thread = NULL,
            vault_trades = NULL WHERE id = ?1",
        params![id, content.body, json(&content.card)?, json(&content.otp)?, json(&content.txn)?,
            json(&content.reminder)?, content.search_extra],
    )?;
    if let Some(t) = &content.txn {
        tx.execute(
            "UPDATE transactions SET ts_ms = (SELECT ts_ms FROM messages WHERE id = ?1), method = ?2,
                last4 = ?3, merchant = ?4, ref_id = ?5, balance = ?6, budget_category = ?7 WHERE msg_id = ?1",
            params![id, t.payment_method.as_str(), t.account_last4, t.merchant_or_vpa, t.reference_id, t.available_balance,
                sms_engine::budget::categorize_merchant_expense(t.merchant_or_vpa.as_deref(), &content.body).as_str()],
        )?;
    }
    Ok(())
}

fn json<T: Serialize>(value: &Option<T>) -> Result<Option<String>> {
    Ok(value.as_ref().map(serde_json::to_string).transpose()?)
}

fn restore_parts(tx: &Transaction<'_>, msg: i64, key: &Key) -> Result<()> {
    let mut stmt = tx.prepare_cached(
        "SELECT part_id, seq, vault_record, vault_thumb FROM mms_parts WHERE msg_id = ?1 AND vault_record IS NOT NULL",
    )?;
    let origin = message_origin(tx, msg)?;
    for part in stmt.query_map([msg], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, u32>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, Option<String>>(3)?,
        ))
    })? {
        let (id, seq, encrypted, thumb) = part?;
        check_origin(&encrypted, origin)?;
        let part: PartContent = decrypt(tx, &encrypted, Some(seq), key)?;
        let thumb: Option<String> = thumb
            .map(|r| {
                check_origin(&r, origin)?;
                decrypt(tx, &r, Some(seq ^ (1 << 31)), key)
            })
            .transpose()?
            .or(part.thumb);
        tx.execute(
            "UPDATE mms_parts SET name = ?2, data = ?3, thumb = ?4, vault_record = NULL, vault_thumb = NULL WHERE part_id = ?1",
            params![id, part.name, part.image.as_deref().map(decode).transpose()?, thumb.as_deref().map(decode).transpose()?],
        )?;
    }
    Ok(())
}

#[derive(Debug)]
pub struct VaultMove {
    pub message_ids: Vec<i64>,
    pub database_cleanup_failed: bool,
}

fn thread_message_ids(conn: &Connection, thread: i64) -> Result<Vec<i64>> {
    Ok(conn.prepare_cached("SELECT id FROM messages WHERE thread_id = ?1")?
        .query_map([thread], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?)
}

impl Store {
    pub fn vault_migration_pending(&self) -> Result<bool> {
        Ok(self.conn.prepare_cached(
            "SELECT 1 FROM meta WHERE key = 'vault_scrub'
             UNION ALL SELECT 1 FROM messages m JOIN vault_threads v USING(thread_id) WHERE m.vault_record IS NULL
             UNION ALL SELECT 1 FROM vault_unlinked_trades
                 WHERE sealed = 0 AND (EXISTS (SELECT 1 FROM vault_keys) OR EXISTS (SELECT 1 FROM vault_threads))
             LIMIT 1",
        )?.exists([])?)
    }

    pub fn unlock_vault(&mut self, key: &Key) -> Result<()> {
        self.unlock_vault_with_wrap(key, None)
    }

    pub fn unlock_vault_with_wrap(&mut self, key: &Key, native_wrap: Option<&str>) -> Result<()> {
        let tx = crate::write_tx(&mut self.conn)?;
        let public = if let Some(public) = active_public(&tx)? {
            read_drop_key(&tx, &public)?.open(key)?;
            public
        } else {
            let restored = keys(&tx)?.into_iter().find(|k| k.open(key).is_ok());
            match restored {
                Some(k) => {
                    tx.execute(
                        "UPDATE vault_keys SET active = 1 WHERE public = ?1",
                        [k.public.as_slice()],
                    )?;
                    k.public
                }
                None => {
                    let k = DropKey::new(key)?;
                    add_key(&tx, &k, true)?;
                    k.public
                }
            }
        };
        if let Some(wrapped) = native_wrap {
            tx.execute(
                "UPDATE vault_keys SET wrapped_data_key = ?2 WHERE public = ?1",
                params![public.as_slice(), wrapped],
            )?;
        }
        let ids: Vec<i64> = tx.prepare_cached(
            "SELECT m.id FROM messages m JOIN vault_threads v USING(thread_id) WHERE m.vault_record IS NULL",
        )?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        for id in &ids {
            seal_message(&tx, *id, &public, Some(key))?;
        }
        let unlinked_sealed = seal_unlinked_trades(&tx, &public, key)?;
        if !ids.is_empty() || unlinked_sealed {
            mark_scrub_pending(&tx)?;
        }
        tx.commit()?;
        self.scrub_vault_history()
    }

    pub fn set_vaulted(&mut self, threads: &[i64], vaulted: bool, key: &Key) -> Result<VaultMove> {
        let tx = crate::write_tx(&mut self.conn)?;
        let public = active_public(&tx)?.ok_or(StoreError::Invalid("Unlock the vault first"))?;
        let mut scrub = false;
        let mut message_ids = Vec::new();
        for &thread in threads {
            if vaulted {
                tx.execute(
                    "INSERT OR IGNORE INTO vault_threads(thread_id) SELECT thread_id FROM threads WHERE thread_id = ?1",
                    [thread],
                )?;
                for id in unsealed_ids(&tx, thread)? {
                    seal_message(&tx, id, &public, Some(key))?;
                    scrub = true;
                }
                message_ids.extend(thread_message_ids(&tx, thread)?);
            } else if is_vaulted(&tx, thread)? {
                for id in thread_message_ids(&tx, thread)? {
                    restore_message(&tx, id, key)?;
                }
                tx.execute("DELETE FROM vault_threads WHERE thread_id = ?1", [thread])?;
                recompute_thread(&tx, thread)?;
            }
        }
        if scrub {
            mark_scrub_pending(&tx)?;
        }
        tx.commit()?;
        Ok(VaultMove {
            message_ids,
            database_cleanup_failed: self.scrub_vault_history().is_err(),
        })
    }

    pub(crate) fn scrub_vault_history(&self) -> Result<()> {
        let pending = self
            .conn
            .prepare_cached("SELECT 1 FROM meta WHERE key = 'vault_scrub'")?
            .exists([])?;
        if pending {
            self.conn.execute_batch("VACUUM;")?;
            let busy: i64 = self
                .conn
                .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))?;
            if busy != 0 {
                return Err(StoreError::Invalid(
                    "Database cleanup is still pending. Reopen the vault to finish.",
                ));
            }
            self.conn
                .execute("DELETE FROM meta WHERE key = 'vault_scrub'", [])?;
        }
        Ok(())
    }

    pub fn reset_vault(&mut self) -> Result<()> {
        let tx = crate::write_tx(&mut self.conn)?;
        tx.execute_batch(
            "DELETE FROM stock_trades WHERE source_sms_id IN (
                 SELECT m.id FROM messages m JOIN vault_threads v USING(thread_id)
             );
             UPDATE native_receipts SET
                 notification_id = CASE WHEN notification_id LIKE 'v2:%' THEN notification_id END,
                 sms_fingerprint = CASE WHEN sms_fingerprint LIKE 'v2:%' THEN sms_fingerprint END
             WHERE message_id IN (SELECT m.id FROM messages m JOIN vault_threads v USING(thread_id));
             DELETE FROM reminders_done WHERE msg_id IN (SELECT m.id FROM messages m JOIN vault_threads v USING(thread_id));
             DELETE FROM archived_threads WHERE thread_id IN (SELECT thread_id FROM vault_threads);
             DELETE FROM messages WHERE thread_id IN (SELECT thread_id FROM vault_threads);
             DELETE FROM threads WHERE thread_id IN (SELECT thread_id FROM vault_threads);
             DELETE FROM vault_threads;
             DELETE FROM vault_unlinked_trades;
             DELETE FROM vault_keys;",
        )?;
        mark_scrub_pending(&tx)?;
        tx.commit()?;
        self.scrub_vault_history()
    }

    pub fn reveal_message(&self, row: &mut ParsedSms, key: &Key) -> Result<()> {
        if let Some(encrypted) = message_record(&self.conn, row.sms.id)? {
            decrypt::<Content>(&self.conn, &encrypted, None, key)?.reveal(row);
        }
        Ok(())
    }

    pub(crate) fn vault_transaction(
        &self,
        msg: i64,
        key: &Key,
    ) -> Result<Option<(String, ExtractedTransaction)>> {
        let Some(encrypted) = message_record(&self.conn, msg)? else {
            return Ok(None);
        };
        match decrypt::<Content>(&self.conn, &encrypted, None, key) {
            Ok(content) => Ok(content.txn.map(|txn| (content.body, txn))),
            Err(StoreError::VaultCipher(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn vault_unreadable_threads(&self, key: &Key) -> Result<Vec<i64>> {
        let mut unreadable = std::collections::BTreeSet::new();
        let mut verified = std::collections::HashMap::new();
        let mut stmt = self.conn.prepare_cached(
            "SELECT thread_id, vault_record FROM messages WHERE vault_record IS NOT NULL",
        )?;
        for row in stmt.query_map([], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))? {
            let (thread, encrypted) = row?;
            let record: VaultRecord = serde_json::from_str(&encrypted)?;
            let valid = verified.entry(record.public).or_insert_with(|| {
                read_drop_key(&self.conn, &record.public).is_ok_and(|k| k.open(key).is_ok())
            });
            if !*valid {
                unreadable.insert(thread);
            }
        }
        Ok(unreadable.into_iter().collect())
    }

    pub(crate) fn vault_trades(&self, key: &Key) -> Result<Vec<StockTrade>> {
        let conn = &self.conn;
        let mut trades = Vec::new();
        let mut stmt = conn.prepare_cached(
            "SELECT id FROM messages WHERE vault_trades IS NOT NULL ORDER BY id",
        )?;
        for id in stmt.query_map([], |r| r.get::<_, i64>(0))? {
            let id = id?;
            if let Some(record) = trades_record(conn, id)? {
                match open_trades(conn, id, &record, key) {
                    Ok(revealed) => {
                        for trade in revealed {
                            push_unique_trade(&mut trades, trade);
                        }
                    }
                    Err(StoreError::VaultCipher(_)) => {} // A restored record may require the original key.
                    Err(error) => return Err(error),
                }
            }
        }
        let mut stmt = conn.prepare_cached(
            "SELECT payload FROM vault_unlinked_trades WHERE sealed = 1 ORDER BY id",
        )?;
        for payload in stmt.query_map([], |r| r.get::<_, String>(0))? {
            let record: VaultRecord = serde_json::from_str(&payload?)?;
            if record.message_id != 0 || record.thread_id != 0 {
                return Err(crypto::VaultCipherError.into());
            }
            match open_record::<Vec<StockTrade>>(conn, &record, unlinked_trade_aad(), key) {
                Ok(revealed) => {
                    for trade in revealed {
                        push_unique_trade(&mut trades, trade);
                    }
                }
                Err(StoreError::VaultCipher(_)) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(trades)
    }

}

fn seal_unlinked_trades(tx: &Transaction<'_>, public: &Key, key: &Key) -> Result<bool> {
    let mut stmt = tx.prepare_cached(
        "SELECT id, sealed, payload FROM vault_unlinked_trades ORDER BY id",
    )?;
    let rows: Vec<(i64, i64, String)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    if rows.is_empty() {
        return Ok(false);
    }
    let mut has_unsealed = false;
    let mut readable_ids = Vec::new();
    let mut merged = Vec::new();
    for (row_id, sealed, payload) in rows {
        if sealed == 0 {
            has_unsealed = true;
            readable_ids.push(row_id);
            push_unique_trade(&mut merged, serde_json::from_str(&payload)?);
        } else {
            let record: VaultRecord = serde_json::from_str(&payload)?;
            if record.message_id != 0 || record.thread_id != 0 {
                return Err(crypto::VaultCipherError.into());
            }
            match open_record::<Vec<StockTrade>>(tx, &record, unlinked_trade_aad(), key) {
                Ok(revealed) => {
                    readable_ids.push(row_id);
                    for trade in revealed {
                        push_unique_trade(&mut merged, trade);
                    }
                }
                Err(StoreError::VaultCipher(_)) => {}
                Err(error) => return Err(error),
            }
        }
    }
    if has_unsealed || readable_ids.len() > 1 {
        for row_id in readable_ids {
            tx.execute("DELETE FROM vault_unlinked_trades WHERE id = ?1", [row_id])?;
        }
        if !merged.is_empty() {
            let mut record = VaultRecord {
                public: *public,
                message_id: 0,
                thread_id: 0,
                drop_box: false,
                ciphertext: String::new(),
                legacy_trade_ciphertext: None,
                legacy_trade_batches: Vec::new(),
            };
            seal_record(&mut record, unlinked_trade_aad(), Some(key), &merged)?;
            tx.execute(
                "INSERT INTO vault_unlinked_trades(sealed, payload) VALUES (1, ?1)",
                [serde_json::to_string(&record)?],
            )?;
        }
    }
    Ok(has_unsealed)
}

fn keys(conn: &Connection) -> Result<Vec<DropKey>> {
    Ok(conn
        .prepare_cached(
            "SELECT public, wrapped_private, wrapped_data_key FROM vault_keys ORDER BY public",
        )?
        .query_map([], |r| {
            Ok(DropKey {
                public: r.get(0)?,
                wrapped_private: r.get(1)?,
                wrapped_data_key: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn write_thumbnail(tx: &Transaction<'_>, part: i64, bytes: &[u8]) -> Result<bool> {
    let row: Option<(u32, String)> = tx.query_row(
        "SELECT seq, vault_record FROM mms_parts WHERE part_id = ?1 AND kind = 'image' AND vault_record IS NOT NULL",
        [part], |r| Ok((r.get(0)?, r.get(1)?)),
    ).optional()?;
    let n = if let Some((seq, record)) = row {
        let part_record: VaultRecord = serde_json::from_str(&record)?;
        let public = active_public(tx)?.ok_or(StoreError::Invalid(
            "Unlock the vault to store the thumbnail",
        ))?;
        let aad = aad(
            part_record.message_id,
            part_record.thread_id,
            Some(seq ^ (1 << 31)),
        );
        let sealed = crypto::drop_seal(
            &public,
            &aad,
            &Zeroizing::new(serde_json::to_vec(&encode_image(bytes))?),
        )?;
        let thumb = VaultRecord {
            public,
            drop_box: true,
            ciphertext: B64.encode(sealed),
            ..part_record
        };
        tx.execute(
            "UPDATE mms_parts SET vault_thumb = ?2, display_ok = 1 WHERE part_id = ?1",
            params![part, serde_json::to_string(&thumb)?],
        )?
    } else {
        tx.execute(
            "UPDATE mms_parts SET thumb = ?2, display_ok = 1 WHERE part_id = ?1 AND kind = 'image'",
            params![part, bytes],
        )?
    };
    Ok(n > 0)
}

impl Store {
    pub(crate) fn vault_image(
        &self,
        part: i64,
        thumb: bool,
        key: Option<&Key>,
    ) -> Result<Option<(String, Vec<u8>)>> {
        let Some(key) = key else { return Ok(None) };
        let row: Option<(i64, u32, String, String, Option<String>)> = self
            .conn
            .query_row(
                "SELECT msg_id, seq, content_type, vault_record, vault_thumb FROM mms_parts
             WHERE part_id = ?1 AND display_ok = 1 AND kind = 'image' AND vault_record IS NOT NULL",
                [part],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()?;
        let Some((msg, seq, mime, record, separate_thumb)) = row else {
            return Ok(None);
        };
        if !crate::mms::IMAGE_TYPES.contains(&mime.as_str()) {
            return Ok(None);
        }
        let origin = message_origin(&self.conn, msg)?;
        check_origin(&record, origin)?;
        let bytes = if let (true, Some(thumbnail)) = (thumb, separate_thumb) {
            check_origin(&thumbnail, origin)?;
            Some(decrypt(&self.conn, &thumbnail, Some(seq ^ (1 << 31)), key)?)
        } else {
            let p: PartContent = decrypt(&self.conn, &record, Some(seq), key)?;
            if thumb { p.thumb } else { p.image }
        };
        Ok(bytes
            .as_deref()
            .map(decode)
            .transpose()?
            .map(|bytes| (if thumb { "image/jpeg".into() } else { mime }, bytes)))
    }
}

impl Store {
    pub fn vault_archive(&self) -> Result<VaultArchive> {
        let mut records = std::collections::BTreeMap::new();
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, vault_record, txn_json, vault_trades FROM messages WHERE vault_record IS NOT NULL ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Option<String>>(3)?,
            ))
        })?;
        for row in rows {
            let (id, encrypted, finance, trades) = row?;
            records.insert(
                id,
                VaultMessage {
                    record: serde_json::from_str(&encrypted)?,
                    trades: trades.as_deref().map(serde_json::from_str).transpose()?,
                    finance: finance.as_deref().map(serde_json::from_str).transpose()?,
                    parts: self.vault_archive_parts(id)?,
                },
            );
        }
        let mut unlinked_trades = Vec::new();
        let mut stmt = self.conn.prepare_cached(
            "SELECT payload FROM vault_unlinked_trades WHERE sealed = 1 ORDER BY id",
        )?;
        for payload in stmt.query_map([], |r| r.get::<_, String>(0))? {
            unlinked_trades.push(serde_json::from_str(&payload?)?);
        }
        Ok(VaultArchive {
            keys: keys(&self.conn)?,
            records,
            unlinked_trades,
        })
    }

    fn vault_archive_parts(&self, id: i64) -> Result<Vec<VaultPart>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT seq, kind, content_type, size, display_ok, vault_record, vault_thumb
             FROM mms_parts WHERE msg_id = ?1 AND vault_record IS NOT NULL ORDER BY seq",
        )?;
        stmt.query_map([id], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, Option<String>>(6)?,
            ))
        })?
        .map(|r| {
            let (seq, kind, content_type, size, display_ok, record, thumb) = r?;
            Ok(VaultPart {
                seq,
                kind,
                content_type,
                size,
                display_ok,
                record: serde_json::from_str(&record)?,
                thumb: thumb.as_deref().map(serde_json::from_str).transpose()?,
            })
        })
        .collect()
    }
}

pub(crate) fn validate_archive(
    vault: &VaultArchive,
    messages: &[RawSms],
    threads: &[i64],
) -> Result<()> {
    use std::collections::{HashMap, HashSet};
    let thread_ids: HashSet<_> = threads.iter().copied().collect();
    let messages: HashMap<_, _> = messages.iter().map(|m| (m.id, m)).collect();
    let publics: HashSet<_> = vault.keys.iter().map(|k| k.public).collect();
    let invalid = StoreError::Invalid("invalid encrypted vault archive");
    if publics.len() != vault.keys.len()
        || vault.keys.iter().any(|k| {
            k.wrapped_private.len() != 60
                || k.wrapped_data_key
                    .as_ref()
                    .is_some_and(|wrap| wrap.len() > 4096)
        })
    {
        return Err(invalid);
    }
    for (id, sealed) in &vault.records {
        let Some(m) = messages.get(id) else {
            return Err(invalid);
        };
        let anchor = &sealed.record;
        let valid = |r: &VaultRecord| {
            r.message_id == anchor.message_id
                && r.thread_id == anchor.thread_id
                && crate::ids::valid_id(r.message_id)
                && crate::ids::valid_id(r.thread_id)
                && publics.contains(&r.public)
                && r.ciphertext.len() >= if r.drop_box { 80 } else { 40 }
        };
        if !thread_ids.contains(&m.thread_id)
            || !m.body.is_empty()
            || m.rcs_rich_card.is_some()
            || !valid(anchor)
            || sealed.trades.as_ref().is_some_and(|r| !valid(r) || r.public != anchor.public)
            || sealed
                .finance
                .as_ref()
                .is_some_and(|t| *t != finance_only(t))
            || sealed.parts.len() > crate::mms::MAX_ATTACHMENTS
            || sealed.parts.iter().any(|p| {
                p.seq >= 1 << 31 || !valid(&p.record) || p.thumb.as_ref().is_some_and(|r| !valid(r))
            })
        {
            return Err(invalid);
        }
    }
    if messages
        .values()
        .any(|m| thread_ids.contains(&m.thread_id) && !vault.records.contains_key(&m.id))
    {
        return Err(invalid);
    }
    for r in &vault.unlinked_trades {
        if r.message_id != 0
            || r.thread_id != 0
            || !publics.contains(&r.public)
            || r.ciphertext.len() < if r.drop_box { 80 } else { 40 }
            || r.legacy_trade_ciphertext.is_some()
            || !r.legacy_trade_batches.is_empty()
        {
            return Err(invalid);
        }
    }
    Ok(())
}

pub(crate) fn restore_archive_keys(tx: &Transaction<'_>, vault: &VaultArchive) -> Result<()> {
    for k in &vault.keys {
        add_key(tx, k, false)?;
    }
    Ok(())
}

pub(crate) fn restore_archive_unlinked_trades(
    tx: &Transaction<'_>,
    vault: &VaultArchive,
) -> Result<()> {
    for record in &vault.unlinked_trades {
        let json = serde_json::to_string(record)?;
        tx.execute(
            "INSERT INTO vault_unlinked_trades(sealed, payload)
             SELECT 1, ?1 WHERE NOT EXISTS (
                 SELECT 1 FROM vault_unlinked_trades WHERE sealed = 1 AND payload = ?1
             )",
            [json],
        )?;
    }
    Ok(())
}

pub(crate) fn restored_matches(
    tx: &Transaction<'_>,
    record: &VaultRecord,
) -> Result<Vec<(i64, i64)>> {
    Ok(tx
        .prepare_cached("SELECT id, thread_id FROM messages WHERE vault_record = ?1 ORDER BY id")?
        .query_map([serde_json::to_string(record)?], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?
        .collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn restore_archive_parts(
    tx: &Transaction<'_>,
    id: i64,
    parts: &[VaultPart],
) -> Result<()> {
    for p in parts {
        tx.execute(
            "INSERT INTO mms_parts(msg_id, seq, kind, content_type, size, display_ok, vault_record, vault_thumb)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![id, p.seq, p.kind, p.content_type, p.size, p.display_ok, serde_json::to_string(&p.record)?, json(&p.thumb)?],
        )?;
    }
    Ok(())
}

pub(crate) fn seal_restored_threads(tx: &Transaction<'_>, encrypted_archive: bool) -> Result<bool> {
    let ids: Vec<i64> = tx.prepare_cached(
        "SELECT m.id FROM messages m JOIN vault_threads v USING(thread_id) WHERE m.vault_record IS NULL",
    )?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    if ids.is_empty() {
        return Ok(false);
    }
    let Some(public) = active_public(tx)? else {
        return if encrypted_archive {
            Err(StoreError::Invalid(
                "Unlock the vault before merging encrypted and existing messages",
            ))
        } else {
            Ok(false)
        };
    };
    for id in ids {
        seal_message(tx, id, &public, None)?;
    }
    mark_scrub_pending(tx)?;
    Ok(true)
}

pub(crate) fn mark_scrub_pending(conn: &Connection) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO meta(key, value) VALUES ('vault_scrub', 'pending')",
        [],
    )?;
    Ok(())
}
