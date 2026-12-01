use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use sms_store::IncomingSms;

use crate::core::{Core, IncomingResult};
use crate::error::{CmdError, CmdResult};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Receipt {
    pub message: IncomingSms,
    pub provider_id: Option<i64>,
    pub source: Option<Source>,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub conversation_key: Option<String>,
    pub notification_id: Option<String>,
    pub sms_fingerprint: Option<String>,
    #[serde(default)]
    pub read: bool,
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Source {
    Companion,
    CompanionSms,
}

impl Source {
    fn name(&self) -> &'static str {
        match self {
            Self::Companion => "companion",
            Self::CompanionSms => "companion_sms",
        }
    }
}

// The store never reuses message IDs. A receipt pointing to a deleted ID is
// a tombstone; keep it even if Android no longer holds the notification.
const CLAIM_MS: i64 = 15_000;

fn sql_error(_: rusqlite::Error) -> CmdError {
    CmdError("could not update native receipt history".into())
}

fn provider_deleted(conn: &Connection, id: i64) -> rusqlite::Result<bool> {
    conn.prepare_cached("SELECT 1 FROM provider_tombstones WHERE provider_id = ?1")?
        .exists([id])
}

fn from_notification(conn: &Connection, id: &str) -> rusqlite::Result<Option<(i64, Option<i64>)>> {
    conn.query_row(
        "SELECT r.message_id, m.thread_id FROM native_receipts r
         LEFT JOIN messages m ON m.id = r.message_id WHERE r.notification_id = ?1",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
}

fn from_sms(
    conn: &Connection,
    fingerprint: &str,
    timestamp: i64,
) -> rusqlite::Result<Option<(i64, Option<i64>)>> {
    // An SMSC timestamp can have one-second precision. Only use a unique
    // receipt and never transfer an already-bound identity to another row.
    conn.query_row(
        "SELECT r.message_id, m.thread_id FROM native_receipts r
         LEFT JOIN messages m ON m.id = r.message_id
         WHERE r.sms_fingerprint = ?1 AND r.received_ms BETWEEN ?2 AND ?3
           AND r.provider_id IS NULL
           AND 1 = (SELECT count(*) FROM native_receipts x
                    WHERE x.sms_fingerprint = ?1 AND x.received_ms BETWEEN ?2 AND ?3)",
        params![
            fingerprint,
            timestamp.saturating_sub(30_000),
            timestamp.saturating_add(30_000)
        ],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
}

/// A notification for an SMS that SMS_RECEIVED already stored, when the provider could not
/// link the two (no READ_SMS, or an alphanumeric sender the notification cannot name).
/// Each stored SMS row is claimed by at most one notification, so identical messages
/// never collapse into one. Window: the SMSC and device clocks differ by seconds.
fn claim_sms(conn: &Connection, input: &Receipt) -> rusqlite::Result<Option<(i64, Option<i64>)>> {
    let (Some(key), Some(timestamp), None, Some(Source::Companion)) =
        (&input.notification_id, input.message.timestamp_ms, input.provider_id, &input.source)
    else {
        return Ok(None);
    };
    let sender = sms_types::js::trim(&input.message.sender).to_lowercase();
    let body = sms_types::js::trim(&input.message.body);
    let Some((id, thread_id)) = conn
        .query_row(
            "SELECT m.id, m.thread_id FROM native_receipts s JOIN messages m ON m.id = s.message_id
             WHERE s.source = 'companion_sms' AND m.provider_id IS NULL AND m.is_outgoing = 0
               AND m.body = ?1 AND (m.sender_lc = ?2 OR ?2 LIKE 'companion:%')
               AND m.ts_ms BETWEEN ?3 AND ?4
               AND NOT EXISTS (SELECT 1 FROM native_receipts r
                               WHERE r.message_id = m.id AND r.notification_id IS NOT NULL)
             ORDER BY ABS(m.ts_ms - ?5), m.id LIMIT 1",
            params![
                body,
                sender,
                timestamp.saturating_sub(CLAIM_MS),
                timestamp.saturating_add(CLAIM_MS),
                timestamp
            ],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
        )
        .optional()?
    else {
        return Ok(None);
    };
    conn.execute(
        "INSERT INTO native_receipts(message_id, notification_id, received_ms) VALUES (?1, ?2, ?3)",
        params![id, key, timestamp],
    )?;
    Ok(Some((id, Some(thread_id))))
}

fn link_sms(
    conn: &Connection,
    input: &Receipt,
    pid: i64,
) -> rusqlite::Result<Option<(i64, Option<i64>)>> {
    let (Some(fingerprint), Some(timestamp)) = (&input.sms_fingerprint, input.message.timestamp_ms)
    else {
        return Ok(None);
    };
    if conn
        .prepare_cached("SELECT 1 FROM messages WHERE provider_id = ?1")?
        .exists([pid])?
    {
        return Ok(None);
    }
    let Some((id, thread_id)) = from_sms(conn, fingerprint, timestamp)? else {
        return Ok(None);
    };
    let tx = conn.unchecked_transaction()?;
    if thread_id.is_some() {
        tx.execute(
            "UPDATE messages SET provider_id = ?1, provider_kind = 'sms' WHERE id = ?2",
            params![pid, id],
        )?;
    } else {
        tx.execute(
            "INSERT OR IGNORE INTO provider_tombstones VALUES (?1)",
            [pid],
        )?;
    }
    tx.execute(
        "UPDATE native_receipts SET provider_id = ?1 WHERE message_id = ?2",
        params![pid, id],
    )?;
    if let Some(key) = &input.notification_id {
        tx.execute(
            "INSERT INTO native_receipts(message_id, notification_id, provider_id, received_ms)
             VALUES (?1, ?2, ?3, ?4)",
            params![id, key, pid, timestamp],
        )?;
    }
    tx.commit()?;
    Ok(Some((id, thread_id)))
}

pub(crate) fn ingest(
    core: &mut Core,
    input: &Receipt,
    replay: bool,
) -> CmdResult<Option<(IncomingResult, bool)>> {
    let conn = core.store().connection();
    let replay = replay || input.source.is_some();
    if let Some(pid) = input.provider_id
        && replay
        && provider_deleted(conn, pid).map_err(sql_error)?
    {
        return Ok(None);
    }
    let matched = if replay {
            let notification = input
            .notification_id
            .as_deref()
            .map(|key| from_notification(conn, key))
            .transpose()
            .map_err(sql_error)?
            .flatten();
        match (notification, input.provider_id) {
            (None, Some(pid)) => link_sms(conn, input, pid).map_err(sql_error)?,
            (None, None) => claim_sms(conn, input).map_err(sql_error)?,
            (known, _) => known,
        }
    } else {
        None
    };
    if let Some((id, thread_id)) = matched {
        let Some(thread_id) = thread_id else {
            return Ok(None);
        };
        if input.read {
            core.mark_read(id)?;
        }
        return Ok(Some((
            core.incoming_result(id, thread_id, false)?,
            input.provider_id.is_some() || input.read,
        )));
    }

    let result = core.ingest_with_receipt(&input.message, input.provider_id, |tx, sms, inserted| {
        if input.notification_id.is_some() || (inserted && input.source == Some(Source::CompanionSms)) {
            tx.execute(
                "INSERT INTO native_receipts(message_id, source, notification_id, sms_fingerprint, provider_id, received_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    sms.id,
                    input.source.as_ref().map(Source::name),
                    input.notification_id,
                    input.sms_fingerprint,
                    input.provider_id,
                    sms.timestamp_ms
                ],
            )?;
        }
        if inserted && input.source == Some(Source::Companion) && input.message.protocol.is_none() {
            tx.execute("UPDATE messages SET protocol = NULL WHERE id = ?1", [sms.id])?;
        }
        Ok(())
    })?;
    if result.inserted && input.read {
        core.mark_read(result.notification.message.sms.id)?;
    }
    Ok(Some((result, false)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sms_store::Store;
    use sms_types::MessageProtocol;

    fn core() -> Core {
        Core::new(Store::open_in_memory(0).unwrap())
    }

    fn receipt(source: Option<Source>, timestamp: i64) -> Receipt {
        Receipt {
            message: serde_json::from_value(serde_json::json!({
                "sender": "+919876543210",
                "body": "OK",
                "timestampMs": timestamp,
                "simSlot": 0,
                "isKnownContact": false
            }))
            .unwrap(),
            source,
            provider_id: None,
            notification_id: None,
            conversation_key: None,
            sms_fingerprint: None,
            read: false,
        }
    }

    fn stored(core: &mut Core, input: &Receipt) -> IncomingResult {
        ingest(core, input, true).unwrap().unwrap().0
    }

    #[test]
    fn separate_identical_messages_and_only_dedup_notification_replays() {
        let mut core = core();
        let sms = receipt(Some(Source::CompanionSms), 100_000);
        assert!(stored(&mut core, &sms).inserted);
        assert!(stored(&mut core, &sms).inserted);

        let mut companion = receipt(Some(Source::Companion), 200_001);
        companion.notification_id = Some("conversation:message:1".into());
        let first = stored(&mut core, &companion);
        assert_eq!(first.notification.message.sms.protocol, None);
        assert!(!stored(&mut core, &companion).inserted);
        companion.notification_id = Some("conversation:message:2".into());
        companion.message.protocol = Some(MessageProtocol::Rcs);
        let second = stored(&mut core, &companion);
        assert!(second.inserted);
        assert_eq!(
            second.notification.message.sms.protocol,
            Some(MessageProtocol::Rcs)
        );
        assert_ne!(
            first.notification.message.sms.id,
            second.notification.message.sms.id
        );
    }

    #[test]
    fn deleted_notifications_do_not_return_after_reopening_store() {
        let store_path =
            std::env::temp_dir().join(format!("snipt-receipt-{}.db", std::process::id()));
        let mut companion = receipt(Some(Source::Companion), 100_000);
        companion.notification_id = Some("conversation:message:1".into());
        {
            let mut core = Core::new(Store::open(&store_path, 0).unwrap());
            let id = stored(&mut core, &companion).notification.message.sms.id;
            assert_eq!(core.delete_messages(&[id]).unwrap(), 1);
        }
        let mut core = Core::new(Store::open(&store_path, 0).unwrap());
        assert!(ingest(&mut core, &companion, true).unwrap().is_none());
        companion.notification_id = Some("conversation:message:2".into());
        assert!(stored(&mut core, &companion).inserted);
        drop(core);
        std::fs::remove_file(store_path).unwrap();
    }

    #[test]
    fn unlinked_sms_deletion_transfers_to_its_provider_id_only_once() {
        let mut core = core();
        let mut sms = receipt(Some(Source::CompanionSms), 100_000);
        sms.sms_fingerprint = Some("exact-sender-body-sent-time-subscription".into());
        let id = stored(&mut core, &sms).notification.message.sms.id;
        assert_eq!(core.delete_messages(&[id]).unwrap(), 1);

        let mut provider = receipt(None, 100_010);
        provider.provider_id = Some(601);
        provider.sms_fingerprint = sms.sms_fingerprint.clone();
        assert!(ingest(&mut core, &provider, true).unwrap().is_none());
        assert!(ingest(&mut core, &provider, true).unwrap().is_none());

        provider.provider_id = Some(602);
        assert!(stored(&mut core, &provider).inserted);
    }

    #[test]
    fn notification_claims_one_stored_sms_without_provider_access() {
        let mut core = core();
        for ts in [100_000, 101_000] {
            assert!(stored(&mut core, &receipt(Some(Source::CompanionSms), ts)).inserted);
        }
        let mut note = receipt(Some(Source::Companion), 100_500);
        note.notification_id = Some("n:1".into());
        assert!(!stored(&mut core, &note).inserted);
        note.notification_id = Some("n:2".into());
        assert!(!stored(&mut core, &note).inserted);
        // Both stored SMS rows are claimed; a third identical notification is a new message.
        note.notification_id = Some("n:3".into());
        assert!(stored(&mut core, &note).inserted);
    }

    #[test]
    fn ambiguous_sms_fingerprints_do_not_merge() {
        let mut core = core();
        let mut sms = receipt(Some(Source::CompanionSms), 100_000);
        sms.sms_fingerprint = Some("shared-smsc-timestamp".into());
        assert!(stored(&mut core, &sms).inserted);
        assert!(stored(&mut core, &sms).inserted);
        let mut provider = receipt(None, 100_010);
        provider.provider_id = Some(601);
        provider.sms_fingerprint = sms.sms_fingerprint;
        assert!(stored(&mut core, &provider).inserted);
    }

    #[test]
    fn incoming_receipt_carries_thread_inbox_tab_for_widgets() {
        let mut core = core();
        let mut bank = receipt(None, 200_000);
        bank.provider_id = Some(701);
        bank.message.sender = "VM-HDFCBK-S".into();
        bank.message.body = "INR 500.00 debited from A/c XX1234 via UPI".into();
        let bank_res = stored(&mut core, &bank);
        assert_eq!(bank_res.thread.inbox_tab, sms_types::InboxTab::Banking);

        let mut otp = receipt(None, 200_100);
        otp.provider_id = Some(702);
        otp.message.sender = "VM-OTPSND-S".into();
        otp.message.body = "Your OTP for HDFC transaction is 482910".into();
        let otp_res = stored(&mut core, &otp);
        assert!(otp_res.notification.message.otp.is_some());
        assert_eq!(otp_res.thread.inbox_tab, sms_types::InboxTab::Otp);
    }
}
