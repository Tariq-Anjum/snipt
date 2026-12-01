//! Backup restore as one atomic merge (R2 #2, R4 #1-#3).
//!
//! Rules:
//! - Everything is validated before the first write: message / thread /
//!   archived-thread / completed-reminder ids must be in `1..=MAX_ID`,
//!   message ids unique within the archive, SIM slots 0/1, timestamps in the
//!   JS `Date` range. A bad archive changes nothing.
//! - Presence is a multiset match against rows that existed *before* the
//!   restore: an incoming message matches one not-yet-matched stored row
//!   with the same identity (sender case-insensitive, timestamp, body,
//!   direction, SIM slot, transport). Rows inserted by this restore are
//!   never match candidates, so N identical archive rows against M stored
//!   ones insert `max(0, N - M)`; rows differing only by SIM or transport
//!   are distinct.
//! - Thread mapping is derived from the matched rows: an incoming thread
//!   whose matched messages live in exactly one local thread maps there; in
//!   several local threads the archive is ambiguous and refused (nothing is
//!   written). An incoming thread without matches keeps its id when the
//!   local thread with that id has the same sender, otherwise joins the
//!   sender's existing local thread, otherwise keeps its id when it is
//!   free and keepable, else gets a fresh id.
//! - An archive id is stored verbatim only when it is free locally and
//!   keepable ([`crate::ids::keepable`]: at most `MAX_EXTERNAL_ID`, and not
//!   below the allocator's high-water mark, i.e. never used or retired
//!   locally). Everything else is remapped through the allocator, so an
//!   archive can neither exhaust the id space nor bring back a retired id a
//!   stale notification action or send callback still names.
//! - Archived-thread and completed-reminder references follow the maps;
//!   references to ids not in the archive are ignored.
//! - A backup stock trade whose source message matches several local twins
//!   is ambiguous and refuses the whole restore (nothing is written).
//! - All writes (messages, thread recompute, archive flags, blocked senders,
//!   reminders, settings) commit in one `BEGIN IMMEDIATE` transaction.
//!
//! Restoring into an empty store keeps every id unchanged, so TS-written
//! `.mysms.enc` archives restore exactly as before (parity fixtures).

use std::collections::{BTreeSet, HashMap, HashSet};

use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use sms_types::{RawSms, time::is_valid_timestamp_ms};
use sms_crypto::message_vault::{Key, VaultArchive, VaultMessage, VaultRecord};

use crate::ids::{IdKind, allocate, keepable, stored_next, valid_id};
use crate::ingest::{IngestReport, insert_analyzed, insert_message};
use crate::threads::recompute_thread;
use crate::{Result, Store, StoreError};

/// Restore refused because existing vaulted messages must be compared with the key.
pub const UNLOCK_TO_MERGE: &str =
    "Unlock the vault before merging encrypted and existing messages";
/// Restore refused because a backup trade's message matches several existing twins.
pub const AMBIGUOUS_TRADE_SOURCE: &str =
    "This backup matches more than one existing copy of a message that has a stock trade. Nothing was restored.";

/// An existing local message matching a backup message whose trade link is ambiguous.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateCandidate {
    pub message_id: i64,
    pub thread_id: i64,
    pub sender: String,
    pub timestamp_ms: i64,
    pub preview: String,
    pub attachment_count: usize,
    pub vaulted: bool,
}

/// Decoded archive parts to merge. `settings` are `(key, json)` rows the
/// caller already validated.
#[derive(Default)]
pub struct RestoreInput<'a> {
    pub messages: &'a [RawSms],
    pub archived_thread_ids: &'a [i64],
    pub blocked_senders: &'a [String],
    pub completed_reminder_ids: &'a [i64],
    pub settings: &'a [(&'a str, String)],
    /// Threads the backup had in the vault; mapped like the archived ones.
    pub vault_thread_ids: &'a [i64],
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct RestoreOutcome {
    pub ingest: IngestReport,
    /// Incoming messages stored under a new id (id taken, retired locally
    /// or outside the external id range).
    pub remapped_messages: usize,
    /// Incoming threads stored under another thread id.
    pub remapped_threads: usize,
    pub archived_threads: usize,
    #[serde(default)]
    pub vault_threads: usize,
    pub blocked_senders: usize,
    /// Portfolio records dropped because they were invalid (messages are still restored).
    #[serde(default)]
    pub skipped_portfolio: usize,
}

fn validate(input: &RestoreInput<'_>) -> Result<()> {
    let mut seen = HashSet::with_capacity(input.messages.len());
    for m in input.messages {
        if !valid_id(m.id) || !valid_id(m.thread_id) {
            return Err(StoreError::Invalid("archive id out of range"));
        }
        if !seen.insert(m.id) {
            return Err(StoreError::Invalid("duplicate message id in archive"));
        }
        if m.sim_slot > 1 {
            return Err(StoreError::Invalid("simSlot must be 0 or 1"));
        }
        if !is_valid_timestamp_ms(m.timestamp_ms) {
            return Err(StoreError::Invalid("timestampMs out of range"));
        }
    }
    if input
        .archived_thread_ids
        .iter()
        .chain(input.vault_thread_ids)
        .chain(input.completed_reminder_ids)
        .any(|id| !valid_id(*id))
    {
        return Err(StoreError::Invalid("archive reference id out of range"));
    }
    Ok(())
}

fn row_exists(tx: &Transaction<'_>, sql: &str, id: i64) -> Result<bool> {
    Ok(tx
        .prepare_cached(sql)?
        .query_row([id], |_| Ok(()))
        .optional()?
        .is_some())
}

/// Fresh id not used locally and not claimed by this restore.
fn fresh(tx: &Transaction<'_>, kind: IdKind, claimed: &HashSet<i64>) -> Result<i64> {
    let sql = match kind {
        IdKind::Message => "SELECT 1 FROM messages WHERE id = ?1",
        IdKind::Thread => "SELECT 1 FROM messages WHERE thread_id = ?1 LIMIT 1",
    };
    loop {
        let id = allocate(tx, kind)?;
        if !claimed.contains(&id) && !row_exists(tx, sql, id)? {
            return Ok(id);
        }
    }
}

/// Transport as stored (`protocol`; NULL = SMS).
fn transport(m: &RawSms) -> &'static str {
    match m.protocol {
        Some(sms_types::MessageProtocol::Rcs) => "RCS",
        _ => "SMS",
    }
}

struct MetadataRow {
    id: i64,
    thread_id: i64,
    vault_record: Option<String>,
    body: String,
}

fn metadata_candidates(tx: &Transaction<'_>, m: &RawSms) -> Result<Vec<MetadataRow>> {
    Ok(tx
        .prepare_cached(
            "SELECT id, thread_id, vault_record, body FROM messages
             WHERE sender_lc = ?1 AND ts_ms = ?2 AND is_outgoing = ?3
               AND sim_slot = ?4 AND COALESCE(protocol, 'SMS') = ?5
             ORDER BY id",
        )?
        .query_map(
            params![
                m.sender.to_lowercase(),
                m.timestamp_ms,
                m.is_outgoing,
                m.sim_slot,
                transport(m),
            ],
            |r| {
                Ok(MetadataRow {
                    id: r.get(0)?,
                    thread_id: r.get(1)?,
                    vault_record: r.get(2)?,
                    body: r.get(3)?,
                })
            },
        )?
        .collect::<rusqlite::Result<_>>()?)
}

fn row_matches_body(
    tx: &Transaction<'_>,
    row: &MetadataRow,
    target: &str,
    key: &Key,
) -> Result<bool> {
    match &row.vault_record {
        None => Ok(row.body == target),
        Some(json) => {
            let rec: VaultRecord = serde_json::from_str(json)?;
            Ok(crate::vault::sealed_body(tx, &rec, key)?.as_deref() == Some(target))
        }
    }
}

fn sealed_candidates(
    tx: &Transaction<'_>,
    m: &RawSms,
    v: &VaultMessage,
    key: Option<&Key>,
) -> Result<(Vec<(i64, i64)>, bool, bool)> {
    let exact = crate::vault::restored_matches(tx, &v.record)?;
    if !exact.is_empty() {
        return Ok((exact, false, true));
    }
    let rows = metadata_candidates(tx, m)?;
    if rows.is_empty() {
        return Ok((Vec::new(), false, false));
    }
    let Some(key) = key else {
        return Ok((Vec::new(), true, false));
    };
    let Some(body) = crate::vault::sealed_body(tx, &v.record, key)? else {
        return Ok((Vec::new(), false, false));
    };
    let mut cands = Vec::new();
    for row in rows {
        if row_matches_body(tx, &row, &body, key)? {
            cands.push((row.id, row.thread_id));
        }
    }
    Ok((cands, false, false))
}

fn plain_candidates(
    tx: &Transaction<'_>,
    m: &RawSms,
    key: Option<&Key>,
) -> Result<(Vec<(i64, i64)>, bool, bool)> {
    let mut cands = Vec::new();
    let mut undecided = false;
    for row in metadata_candidates(tx, m)? {
        if row.vault_record.is_none() {
            if row.body == m.body {
                cands.push((row.id, row.thread_id));
            }
        } else if let Some(key) = key {
            if row_matches_body(tx, &row, &m.body, key)? {
                cands.push((row.id, row.thread_id));
            }
        } else {
            undecided = true;
        }
    }
    Ok((cands, undecided, false))
}

fn message_candidates(
    tx: &Transaction<'_>,
    m: &RawSms,
    sealed: Option<&VaultMessage>,
    key: Option<&Key>,
) -> Result<(Vec<(i64, i64)>, bool, bool)> {
    match sealed {
        Some(v) => sealed_candidates(tx, m, v, key),
        None => plain_candidates(tx, m, key),
    }
}

fn build_duplicate_candidates(
    tx: &Transaction<'_>,
    cands: &[(i64, i64)],
    key: Option<&Key>,
) -> Result<Vec<DuplicateCandidate>> {
    let mut out = Vec::with_capacity(cands.len());
    for &(message_id, thread_id) in cands {
        let (sender, timestamp_ms, body, otp_json, vault_record): (
            String,
            i64,
            String,
            Option<String>,
            Option<String>,
        ) = tx.prepare_cached(
            "SELECT sender, ts_ms, body, otp_json, vault_record FROM messages WHERE id = ?1",
        )?.query_row([message_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?;
        let attachment_count: i64 = tx
            .prepare_cached("SELECT COUNT(*) FROM mms_parts WHERE msg_id = ?1")?
            .query_row([message_id], |r| r.get(0))?;
        let vaulted = vault_record.is_some() || crate::vault::is_vaulted(tx, thread_id)?;
        let preview = if let Some(json) = &vault_record {
            match key {
                Some(k) => crate::vault::sealed_preview(tx, json, k)?,
                None => String::new(),
            }
        } else if vaulted && key.is_none() {
            String::new()
        } else {
            let otp: Option<sms_types::ExtractedOtp> =
                otp_json.as_deref().map(serde_json::from_str).transpose()?;
            crate::threads::make_preview(&body, otp.as_ref().map(|o| o.code.as_str()))
        };
        out.push(DuplicateCandidate {
            message_id,
            thread_id,
            sender: if vaulted && key.is_none() { String::new() } else { sender },
            timestamp_ms,
            preview,
            attachment_count: usize::try_from(attachment_count).unwrap_or(0),
            vaulted,
        });
    }
    Ok(out)
}

impl Store {
    /// Merge a decoded backup into the store atomically (see module docs).
    pub fn restore_merge(&mut self, input: &RestoreInput<'_>) -> Result<RestoreOutcome> {
        self.restore_merge_with_portfolio(input, None)
    }

    pub fn restore_merge_with_portfolio(
        &mut self,
        input: &RestoreInput<'_>,
        portfolio: Option<&sms_types::portfolio_data::PortfolioData>,
    ) -> Result<RestoreOutcome> {
        self.restore_merge_with_vault(input, portfolio, None)
    }

    pub fn restore_merge_with_vault(
        &mut self,
        input: &RestoreInput<'_>,
        portfolio: Option<&sms_types::portfolio_data::PortfolioData>,
        vault: Option<&VaultArchive>,
    ) -> Result<RestoreOutcome> {
        self.restore_merge_with_key(input, portfolio, vault, None)
    }

    pub fn restore_merge_with_key(
        &mut self,
        input: &RestoreInput<'_>,
        portfolio: Option<&sms_types::portfolio_data::PortfolioData>,
        vault: Option<&VaultArchive>,
        key: Option<&Key>,
    ) -> Result<RestoreOutcome> {
        validate(input)?;
        if let Some(vault) = vault {
            crate::vault::validate_archive(vault, input.messages, input.vault_thread_ids)?;
        }
        let tx = crate::write_tx(&mut self.conn)?;
        if let Some(vault) = vault {
            crate::vault::restore_archive_keys(&tx, vault)?;
        }
        let encrypted = |id| vault.and_then(|v| v.records.get(&id));
        let mut out = RestoreOutcome::default();
        let msg_next0 = stored_next(&tx, IdKind::Message)?;
        let thread_next0 = stored_next(&tx, IdKind::Thread)?;

        // ---- presence: multiset match against pre-existing rows ----------
        // Nothing is inserted in this phase, so only rows that existed
        // before the restore can match.
        // Two passes (R5 #2): exact identity matches (same id) are reserved
        // across the whole archive first, so a self-restore never maps a row
        // onto its byte-identical twin; the remaining duplicates then prefer
        // a candidate in the same thread. A pick among several equal
        // candidates with no identity or thread affinity is ambiguous: it
        // counts as present but carries no per-message flag.
        let mut consumed: HashSet<i64> = HashSet::new();
        let mut msg_map: HashMap<i64, i64> = HashMap::new();
        let mut exact_or_same_thread: HashSet<i64> = HashSet::new();
        let mut ambiguous: HashSet<i64> = HashSet::new();
        let mut ambiguous_cands: HashMap<i64, Vec<(i64, i64)>> = HashMap::new();
        let mut matched_threads: HashMap<i64, BTreeSet<i64>> = HashMap::new();
        let mut cands_of: Vec<Vec<(i64, i64)>> = Vec::with_capacity(input.messages.len());
        let mut undecided: Vec<bool> = Vec::with_capacity(input.messages.len());
        let mut exact_sealed: HashSet<i64> = HashSet::new();
        for m in input.messages {
            let (cands, und, exact) = message_candidates(&tx, m, encrypted(m.id), key)?;
            if exact {
                exact_sealed.insert(m.id);
            }
            cands_of.push(cands);
            undecided.push(und);
        }
        for (m, cands) in input.messages.iter().zip(&cands_of) {
            if let Some(&(id, t)) = cands.iter().find(|(id, _)| *id == m.id)
                && consumed.insert(id)
            {
                msg_map.insert(m.id, id);
                exact_or_same_thread.insert(m.id);
                matched_threads.entry(m.thread_id).or_default().insert(t);
                out.ingest.skipped_existing += 1;
            }
        }
        for (m, cands) in input.messages.iter().zip(&cands_of) {
            if msg_map.contains_key(&m.id) {
                continue;
            }
            let free: Vec<(i64, i64)> = cands
                .iter()
                .copied()
                .filter(|(id, _)| !consumed.contains(id))
                .collect();
            let pick = free
                .iter()
                .find(|(_, t)| *t == m.thread_id)
                .or_else(|| free.first())
                .copied();
            if let Some((id, t)) = pick {
                if t == m.thread_id {
                    exact_or_same_thread.insert(m.id);
                } else if free.len() > 1 {
                    ambiguous.insert(m.id);
                    ambiguous_cands.insert(m.id, free);
                }
                consumed.insert(id);
                msg_map.insert(m.id, id);
                matched_threads.entry(m.thread_id).or_default().insert(t);
                out.ingest.skipped_existing += 1;
            }
        }
        let trade_sources: HashSet<i64> = portfolio
            .into_iter()
            .flat_map(|p| p.stock_trades.iter().filter_map(|t| t.source_sms_id))
            .chain(
                input
                    .messages
                    .iter()
                    .map(|m| m.id)
                    .filter(|id| encrypted(*id).is_some_and(|v| v.trades.is_some())),
            )
            .collect();
        if input.messages.iter().zip(&undecided).any(|(m, &und)| {
            und && (!msg_map.contains_key(&m.id)
                || (trade_sources.contains(&m.id) && !exact_or_same_thread.contains(&m.id)))
        }) {
            return Err(StoreError::Invalid(UNLOCK_TO_MERGE));
        }
        if let Some(m_id) = input
            .messages
            .iter()
            .map(|m| m.id)
            .find(|id| ambiguous.contains(id) && trade_sources.contains(id))
        {
            let candidates = build_duplicate_candidates(&tx, &ambiguous_cands[&m_id], key)?;
            return Err(StoreError::AmbiguousTradeSource(candidates));
        }

        // ---- thread map --------------------------------------------------
        let mut owner: Vec<(i64, String)> = Vec::new();
        {
            let mut seen = HashSet::new();
            for m in input.messages {
                if seen.insert(m.thread_id) {
                    owner.push((m.thread_id, m.sender.to_lowercase()));
                }
            }
        }
        let active = crate::vault::active_public(&tx)?;
        let foreign: HashSet<i64> = input.messages.iter()
            .filter(|m| encrypted(m.id).is_some_and(|v| Some(v.record.public) != active))
            .map(|m| m.thread_id)
            .collect();
        let mut thread_map: HashMap<i64, i64> = HashMap::new();
        // Incoming ids kept verbatim are reserved up front, so a fresh id
        // handed to a remapped thread never takes one of them.
        let mut claimed_threads: HashSet<i64> = HashSet::new();
        for (t, _) in &owner {
            if keepable(*t, thread_next0)
                && !row_exists(
                    &tx,
                    "SELECT 1 FROM messages WHERE thread_id = ?1 LIMIT 1",
                    *t,
                )?
            {
                claimed_threads.insert(*t);
            }
        }
        let mut targets: HashSet<i64> = HashSet::new();
        for (t, sender_lc) in &owner {
            let target = if let Some(local) = matched_threads.get(t) {
                if local.len() > 1 {
                    return Err(StoreError::Invalid(
                        "archive thread matches messages in several local threads",
                    ));
                }
                *local.iter().next().expect("non-empty")
            } else if foreign.contains(t) {
                if claimed_threads.contains(t) && !targets.contains(t) {
                    *t
                } else {
                    fresh(&tx, IdKind::Thread, &claimed_threads)?
                }
            } else {
                let local_owner: Option<String> = tx
                    .prepare_cached(
                        "SELECT sender_lc FROM messages WHERE thread_id = ?1 ORDER BY ins_seq LIMIT 1",
                    )?
                    .query_row([t], |r| r.get(0))
                    .optional()?;
                if local_owner.as_deref() == Some(sender_lc.as_str()) {
                    *t
                } else if let Some(u) = tx
                    .prepare_cached(
                        "SELECT thread_id FROM messages WHERE sender_lc = ?1 ORDER BY ins_seq LIMIT 1",
                    )?
                    .query_row([sender_lc], |r| r.get::<_, i64>(0))
                    .optional()?
                {
                    u
                } else if local_owner.is_none()
                    && !targets.contains(t)
                    && claimed_threads.contains(t)
                {
                    *t
                } else {
                    fresh(&tx, IdKind::Thread, &claimed_threads)?
                }
            };
            if target != *t {
                out.remapped_threads += 1;
            }
            claimed_threads.insert(target);
            targets.insert(target);
            thread_map.insert(*t, target);
        }

        // ---- messages ----------------------------------------------------
        let mut claimed_msgs: HashSet<i64> = HashSet::new();
        for m in input.messages {
            if !msg_map.contains_key(&m.id)
                && keepable(m.id, msg_next0)
                && !row_exists(&tx, "SELECT 1 FROM messages WHERE id = ?1", m.id)?
            {
                claimed_msgs.insert(m.id);
            }
        }
        let mut touched = BTreeSet::new();
        for m in input.messages {
            if let Some(&local_id) = msg_map.get(&m.id) {
                if let Some(v) = encrypted(m.id) {
                    if exact_sealed.contains(&m.id) {
                        crate::vault::merge_restored_trades(&tx, local_id, v.trades.as_ref())?;
                    } else {
                        let trades = crate::vault::archive_trades(
                            &tx,
                            v,
                            key.expect("content match requires key"),
                        )?;
                        crate::portfolio::place_message_trades(&tx, local_id, trades, false)?;
                    }
                    crate::vault::reconcile_restored_parts(
                        &tx,
                        local_id,
                        v,
                        exact_sealed.contains(&m.id),
                        key,
                    )?;
                }
                continue;
            }
            let id = if claimed_msgs.contains(&m.id) {
                m.id
            } else {
                out.remapped_messages += 1;
                fresh(&tx, IdKind::Message, &claimed_msgs)?
            };
            let thread_id = thread_map[&m.thread_id];
            let sms = RawSms {
                id,
                thread_id,
                ..m.clone()
            };
            let a = self.engine.analyze(&sms);
            if let Some(v) = encrypted(m.id) {
                insert_analyzed(&tx, &sms, &a, None, Some(v))?;
                crate::vault::restore_archive_parts(&tx, id, &v.parts)?;
            } else if !insert_message(&tx, &sms, &a)? {
                return Err(StoreError::Invalid("restore id collision"));
            }
            msg_map.insert(m.id, id);
            touched.insert(thread_id);
            out.ingest.inserted += 1;
        }

        // ---- references, flags, settings ---------------------------------
        for t in input.archived_thread_ids {
            if let Some(mapped) = thread_map.get(t) {
                tx.prepare_cached("INSERT OR IGNORE INTO archived_threads(thread_id) VALUES (?1)")?
                    .execute([mapped])?;
                touched.insert(*mapped);
                out.archived_threads += 1;
            }
        }
        for t in input.vault_thread_ids {
            if let Some(mapped) = thread_map.get(t) {
                tx.prepare_cached("INSERT OR IGNORE INTO vault_threads(thread_id) VALUES (?1)")?
                    .execute([mapped])?;
                out.vault_threads += 1;
            }
        }
        for s in input.blocked_senders {
            if s.trim().is_empty() {
                continue;
            }
            let lc = s.to_lowercase();
            tx.prepare_cached("INSERT OR IGNORE INTO blocked_senders(sender) VALUES (?1)")?
                .execute([&lc])?;
            let ids: Vec<i64> = tx
                .prepare_cached("SELECT thread_id FROM threads WHERE sender_lc = ?1")?
                .query_map([&lc], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            touched.extend(ids);
            out.blocked_senders += 1;
        }
        for r in input.completed_reminder_ids {
            if ambiguous.contains(r) {
                continue;
            }
            if let Some(mapped) = msg_map.get(r) {
                tx.prepare_cached("INSERT OR IGNORE INTO reminders_done(msg_id) VALUES (?1)")?
                    .execute([mapped])?;
            }
        }
        for (key, json) in input.settings {
            tx.prepare_cached(
                "INSERT INTO settings(key, json) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET json = excluded.json",
            )?
            .execute(params![key, json])?;
        }
        for t in &touched {
            recompute_thread(&tx, *t)?;
        }
        if let Some(portfolio) = portfolio {
            // Only affects `sms-N` txn overrides (trades with ambiguous sources already refused above).
            msg_map.retain(|id, _| !ambiguous.contains(id));
            out.skipped_portfolio =
                crate::portfolio::merge_portfolio(&tx, portfolio, &msg_map, false)?.skipped;
        }
        out.ingest.threads_touched = touched.len();
        let scrub = crate::vault::seal_restored_threads(&tx)?;
        tx.commit()?;
        if scrub { self.scrub_vault_history()?; }
        Ok(out)
    }
}
