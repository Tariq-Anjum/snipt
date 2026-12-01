//! The Rust core enforces the message vault: a vaulted thread is not readable, openable, writable-to
//! (through the webview path) or visible in finance while the native vault session is closed.
//! The session is opened only by `Core::set_vault_session` (the JNI bridge), never by a UI flag.

use sms_store::{IncomingSms, OutgoingSms, Store};
use zeroize::Zeroizing;
use snipt_lib::core::{Capabilities, Core, platform_capabilities};

fn now() -> i64 {
    snipt_lib::core::now_ms()
}

fn phone() -> Core {
    let st = Store::open_in_memory(330).unwrap();
    let caps = Capabilities {
        platform: "android",
        can_send: true,
        read_only: false,
        ..platform_capabilities()
    };
    let mut c = Core::with_capabilities(st, caps);
    c.set_vault_key([7u8; 32]);
    c
}

fn sms(sender: &str, body: &str, ts: Option<i64>) -> IncomingSms {
    IncomingSms {
        sender: sender.into(),
        contact_name: None,
        body: body.into(),
        is_known_contact: false,
        sim_slot: 0,
        protocol: None,
        timestamp_ms: ts,
    }
}

const VAULT_KEY: [u8; 32] = [43; 32];

fn unlock(c: &mut Core, ttl: u64) {
    c.set_vault_session(ttl, Some(Zeroizing::new(VAULT_KEY))).unwrap();
}

fn move_in(c: &mut Core, thread: i64) {
    unlock(c, 60_000);
    c.set_threads_vaulted(&[thread], true).unwrap();
    c.set_vault_session(0, None).unwrap();
}

const BANK: &str =
    "Rs 4,321.00 debited from A/c XX1234 on 01-12-26 to VPA shop@upi. Ref 123456789012. -HDFC Bank";

/// A vaulted bank thread and a plain one; the vault is locked.
fn setup() -> (Core, i64, i64) {
    let mut c = phone();
    let bank = c
        .ingest_incoming(&sms("AX-HDFCBK", BANK, None), Some(1))
        .unwrap();
    let other = c
        .ingest_incoming(&sms("+919800000001", "see you at 6", None), Some(2))
        .unwrap();
    let (b, o) = (bank.thread.thread_id, other.thread.thread_id);
    move_in(&mut c, b);
    assert!(!c.vault_session_open());
    (c, b, o)
}

fn locked(e: snipt_lib::error::CmdError) -> bool {
    e.0.contains(snipt_lib::error::VAULT_LOCKED)
}

#[test]
fn locked_vault_refuses_thread_and_messages_and_the_session_reopens_them() {
    let (mut c, b, o) = setup();
    assert!(locked(c.get_thread(b).unwrap_err()));
    assert!(locked(c.messages_page(b, None, None).unwrap_err()));
    // A thread that is not in the vault is unaffected.
    assert!(c.get_thread(o).unwrap().is_some());
    assert_eq!(c.messages_page(o, None, None).unwrap().messages.len(), 1);

    unlock(&mut c, 60_000);
    assert!(c.get_thread(b).unwrap().is_some());
    assert_eq!(c.messages_page(b, None, None).unwrap().messages[0].parsed.sms.body, BANK);

    c.set_vault_session(0, None).unwrap();
    assert!(locked(c.messages_page(b, None, None).unwrap_err()));
}

#[test]
fn an_expired_session_is_closed() {
    let (mut c, b, _) = setup();
    unlock(&mut c, 1);
    std::thread::sleep(std::time::Duration::from_millis(20));
    assert!(!c.vault_session_open());
    assert!(locked(c.get_thread(b).unwrap_err()));
}

#[test]
fn finance_returns_vaulted_transactions_only_as_one_aggregate_while_locked() {
    let (mut c, b, _) = setup();
    let hidden = c.finance_summary(false).unwrap();
    assert!(
        hidden.transactions.iter().all(|t| t.thread_id != b),
        "no individual vaulted row is returned"
    );
    let vault = hidden.vault_locked.expect("the aggregate stands in for the rows");
    assert_eq!(vault.items, 1);
    for period in [vault.today, vault.week, vault.month, vault.all] {
        assert_eq!(period.debit, 4321.0, "Today / Week / Month still include it");
        assert_eq!(period.credit, 0.0);
    }
    assert!(hidden.total_debits >= 4321.0, "the summary totals still include it");
    // The conversation cannot be opened either.
    assert!(locked(c.get_thread(b).unwrap_err()));

    unlock(&mut c, 60_000);
    let shown = c.finance_summary(false).unwrap();
    assert!(shown.vault_locked.is_none());
    let row = shown
        .transactions
        .iter()
        .find(|t| t.thread_id == b)
        .unwrap();
    assert_eq!(row.body, BANK);
    assert_eq!(
        shown.total_debits, hidden.total_debits,
        "totals do not change"
    );
}

#[test]
fn locked_vault_aggregate_buckets_amounts_by_period() {
    let mut c = phone();
    let old = now() - 40 * 86_400_000;
    let r = c
        .ingest_incoming(
            &sms(
                "AX-ICICIB",
                "Rs 250.00 debited from A/c XX5678 on 01-10-26 to VPA cafe@upi. Ref 555555555555. -ICICI Bank",
                Some(old),
            ),
            Some(1),
        )
        .unwrap();
    let t = r.thread.thread_id;
    move_in(&mut c, t);
    let vault = c.finance_summary(false).unwrap().vault_locked.unwrap();
    assert_eq!(vault.items, 1);
    assert_eq!((vault.today.debit, vault.week.debit, vault.month.debit), (0.0, 0.0, 0.0));
    assert_eq!(vault.all.debit, 250.0);
    let (year, month, _) = sms_types::time::local_date(old, 330);
    assert_eq!(vault.months[&format!("{year:04}-{month:02}")].debit, 250.0);
}

#[test]
fn compose_to_a_vaulted_thread_is_refused_while_locked() {
    let (mut c, b, o) = setup();
    let by_id = OutgoingSms {
        thread_id: Some(b),
        address: None,
        body: "hello".into(),
        sim_slot: 0,
        reply_to: None,
    };
    let by_address = OutgoingSms {
        thread_id: None,
        address: Some(" ax-hdfcbk ".into()),
        body: "hello".into(),
        sim_slot: 0,
        reply_to: None,
    };
    let before = c.store().message_count().unwrap();
    assert!(locked(c.queue_outgoing(&by_id).unwrap_err()));
    assert!(locked(c.queue_outgoing(&by_address).unwrap_err()));
    assert_eq!(
        c.store().message_count().unwrap(),
        before,
        "nothing was stored"
    );
    // Other threads and brand new numbers still work.
    let plain = OutgoingSms {
        thread_id: Some(o),
        ..by_id.clone()
    };
    assert!(c.queue_outgoing(&plain).is_ok());
    let fresh = OutgoingSms {
        address: Some("+919811111111".into()),
        ..by_address.clone()
    };
    assert!(c.queue_outgoing(&fresh).is_ok());
    // The native receivers only get ids back, so a notification reply is queued.
    assert!(c.queue_outgoing_native(&by_id).is_ok());
    unlock(&mut c, 60_000);
    assert!(c.queue_outgoing(&by_address).is_ok());
}

#[test]
fn leaving_the_vault_needs_the_session() {
    let (mut c, b, _) = setup();
    assert!(locked(c.set_threads_vaulted(&[b], false).unwrap_err()));
    assert_eq!(c.vault_thread_ids().unwrap(), vec![b]);
    unlock(&mut c, 60_000);
    c.set_threads_vaulted(&[b], false).unwrap();
    assert!(c.vault_thread_ids().unwrap().is_empty());
}

#[test]
fn attachments_are_encrypted_on_move_and_restored_after_unlock() {
    let mut c = phone();
    let incoming = c.ingest_incoming(&sms("AX-HDFCBK", BANK, None), Some(1)).unwrap();
    let msg = incoming.notification.message.sms.id;
    let thread = incoming.thread.thread_id;
    c.store().connection().execute(
        "INSERT INTO mms_parts(part_id, msg_id, seq, kind, content_type, size, name, data, thumb, display_ok)
         VALUES (1, ?1, 0, 'image', 'image/png', 3, 'test', x'010203', x'040506', 1)", [msg],
    ).unwrap();
    move_in(&mut c, thread);
    let cleared: bool = c.store().connection().query_row(
        "SELECT name IS NULL AND data IS NULL AND thumb IS NULL AND vault_record IS NOT NULL
         FROM mms_parts WHERE part_id = 1", [], |r| r.get(0),
    ).unwrap();
    assert!(cleared);
    assert!(locked(c.mms_image(1, false).unwrap_err()));
    unlock(&mut c, 60_000);
    assert_eq!(c.mms_image(1, false).unwrap().data_b64, "AQID");
    assert_eq!(c.mms_image(1, true).unwrap().data_b64, "BAUG");
    c.set_threads_vaulted(&[thread], false).unwrap();
    assert_eq!(c.mms_image(1, true).unwrap().data_b64, "BAUG");
}

#[test]
fn a_message_in_a_vaulted_thread_carries_no_content_for_notifications() {
    let (mut c, b, _) = setup();
    let r = c
        .ingest_incoming(
            &sms("AX-HDFCBK", &format!("{BANK} Your OTP is 482913."), None),
            Some(9),
        )
        .unwrap();
    assert_eq!(r.thread.thread_id, b, "it joined the vaulted thread");
    let n = r.notification;
    assert!(n.vaulted);
    assert!(
        n.notify,
        "the platform still decides whether a generic notice is posted"
    );
    assert!(n.title.is_empty());
    assert!(n.message.sms.body.is_empty() && n.message.sms.sender.is_empty());
    assert!(
        n.message.otp.is_none() && n.message.transaction.is_none() && n.message.reminder.is_none()
    );
    assert!(n.otp_vault.is_none() && n.otp_expires_at_ms.is_none());
    let sealed = c.store().vault_archive().unwrap();
    let record = &sealed.records[&n.message.sms.id].record;
    assert!(record.drop_box, "ingest while locked must use only the public key");
    let cleared: bool = c.store().connection().query_row(
        "SELECT body = '' AND otp_json IS NULL AND search_extra = '' FROM messages WHERE id = ?1",
        [n.message.sms.id], |r| r.get(0),
    ).unwrap();
    assert!(cleared);
    // An unlocked session can recover the code from the ciphertext.
    assert_eq!(c.otp_code(n.message.sms.id).unwrap(), None);
    unlock(&mut c, 60_000);
    assert_eq!(
        c.otp_code(n.message.sms.id).unwrap().as_deref(),
        Some("482913")
    );

    // A normal thread keeps its notification content.
    let p = c
        .ingest_incoming(&sms("+919800000001", "running late", None), Some(10))
        .unwrap();
    assert!(!p.notification.vaulted);
    assert_eq!(p.notification.message.sms.body, "running late");
}

#[test]
fn cleanup_and_otp_purge_skip_vaulted_threads() {
    let mut c = phone();
    let old = now() - 400 * 24 * 3_600_000;
    let otp = c
        .ingest_incoming(
            &sms(
                "AX-ICICIB",
                "Your OTP is 551122 for login. Do not share.",
                Some(old),
            ),
            Some(1),
        )
        .unwrap();
    let (t, id) = (otp.thread.thread_id, otp.notification.message.sms.id);
    move_in(&mut c, t);
    assert_eq!(c.purge_expired_otps().unwrap(), 0);
    assert_eq!(c.store().message_count().unwrap(), 1);
    let scan = c.weekly_scan().unwrap();
    assert!(scan.buckets.iter().all(|b| !b.message_ids.contains(&id)));
    assert_eq!(
        c.apply_cleanup(&scan.buckets.iter().map(|b| b.id).collect::<Vec<_>>())
            .unwrap(),
        0
    );
    assert_eq!(c.store().message_count().unwrap(), 1);

    // Control: out of the vault the same message is purged.
    unlock(&mut c, 60_000);
    c.set_threads_vaulted(&[t], false).unwrap();
    let scan = c.weekly_scan().unwrap();
    assert!(
        scan.buckets.iter().any(|b| b.message_ids.contains(&id)),
        "control: the scan does see this message outside the vault"
    );
    assert_eq!(c.purge_expired_otps().unwrap(), 1);
}

fn trade_sms(c: &mut Core, ts: i64) -> i64 {
    let body = "NSE trade executed. BOUGHT 5 shares of INFY on NSE at avg price INR 1500 via Zerodha.";
    c.ingest_incoming(&sms("AX-ZERDHA-T", body, Some(ts)), Some(30)).unwrap().thread.thread_id
}

#[test]
fn backup_round_trip_keeps_ciphertext_and_requires_the_original_key() {
    let (mut c, b, _) = setup();
    let file = c.backup_create("pass-phrase-1").unwrap();
    assert_eq!(file.vault_excluded, 0);
    let plain = sms_crypto::restore_encrypted_backup(&file.content, "pass-phrase-1").unwrap();
    assert!(plain.messages.iter().all(|m| m.body != BANK));
    assert_eq!(plain.vault_thread_ids, vec![b]);
    let sealed = plain.vault.unwrap();
    assert_eq!(sealed.records.len(), 1);
    assert_eq!(sealed.keys.len(), 1);

    let mut target = phone();
    target.backup_restore(&file.content, "pass-phrase-1").unwrap();
    assert_eq!(target.store().vault_archive().unwrap(), sealed);
    assert!(locked(target.messages_page(b, None, None).unwrap_err()));
    assert_eq!(target.backup_restore(&file.content, "pass-phrase-1").unwrap().ingest.inserted, 0);
    unlock(&mut target, 60_000);
    assert_eq!(target.messages_page(b, None, None).unwrap().messages[0].parsed.sms.body, BANK);

    c.reset_message_vault().unwrap();
    assert!(c.vault_thread_ids().unwrap().is_empty());
    assert!(c.store().vault_archive().unwrap().keys.is_empty());
    c.backup_restore(&file.content, "pass-phrase-1").unwrap();
    c.set_vault_session(60_000, Some(Zeroizing::new([44; 32]))).unwrap();
    let restored = c.vault_thread_ids().unwrap()[0];
    assert!(c.messages_page(restored, None, None).unwrap_err().0.contains("vault_original_key_needed"));
    assert!(c.set_threads_vaulted(&[restored], false).is_err());
}

#[test]
fn portfolio_and_backup_hide_vaulted_trades_while_locked() {
    let mut c = phone();
    let t = trade_sms(&mut c, now());
    assert!(c.portfolio_data().unwrap().stock_trades[0].source_body.is_some());
    move_in(&mut c, t);
    assert!(c.portfolio_data().unwrap().stock_trades.is_empty());
    assert!(serde_json::to_value(c.stock_portfolio().unwrap()).unwrap()["holdings"] == serde_json::json!([]));
    let file = c.backup_create("pass-phrase-3").unwrap();
    let plain = sms_crypto::restore_encrypted_backup(&file.content, "pass-phrase-3").unwrap();
    assert!(plain.portfolio.unwrap().stock_trades.is_empty());
    assert!(plain.vault.unwrap().records.values().any(|message| message.trades.is_some()));
    unlock(&mut c, 60_000);
    let revealed = c.portfolio_data().unwrap();
    assert!(revealed.stock_trades[0].source_body.is_some());
    assert_eq!(revealed.stock_trades[0].quantity, 5.0);
    assert_eq!(serde_json::to_value(c.stock_portfolio().unwrap()).unwrap()["holdings"][0]["quantity"], 5.0);
    assert!(c.portfolio_data_with_vault(false).unwrap().stock_trades.is_empty());

    let mut target = phone();
    target.ingest_incoming(&sms("+919800000001", "Existing message", None), Some(30)).unwrap();
    target.backup_restore(&file.content, "pass-phrase-3").unwrap();
    assert!(target.portfolio_data().unwrap().stock_trades.is_empty());
    unlock(&mut target, 60_000);
    let restored = target.portfolio_data().unwrap().stock_trades.remove(0);
    assert_eq!(restored.symbol, "INFY");
    assert_eq!(restored.source_body, revealed.stock_trades[0].source_body);
    assert_ne!(restored.source_sms_id, revealed.stock_trades[0].source_sms_id);
    assert_eq!(restored.id, format!("sms-trd-{}-INFY", restored.source_sms_id.unwrap()));
}

#[test]
fn locked_finance_has_no_vaulted_row_and_no_merchant_or_account() {
    let (mut c, b, _) = setup();
    let hidden = c.finance_summary(false).unwrap();
    assert!(hidden.transactions.iter().all(|t| t.thread_id != b), "no vaulted row at all");
    assert!(hidden.transactions.iter().all(|t| t.txn.amount != 4321.0));
    assert_eq!(hidden.vault_locked.unwrap().all.debit, 4321.0, "only the aggregate carries the amount");
    assert!(hidden.top_merchants.is_empty(), "the vaulted merchant is not listed");
    assert!(hidden.account_balances.is_empty());
    unlock(&mut c, 60_000);
    let shown = c.finance_summary(false).unwrap();
    let row = shown.transactions.iter().find(|t| t.thread_id == b).unwrap();
    assert!(row.txn.merchant_or_vpa.is_some());
    assert_eq!(row.txn.account_last4.as_deref(), Some("1234"));
    assert_eq!(shown.total_debits, hidden.total_debits);
}

#[test]
fn notification_actions_on_a_vaulted_message_are_rejected() {
    let mut c = phone();
    let r = c.ingest_incoming(&sms("AX-HDFCBK", BANK, None), Some(1)).unwrap();
    let (id, t) = (r.notification.message.sms.id, r.thread.thread_id);
    assert!(c.action_target(id, "AX-HDFCBK").unwrap().is_some());
    move_in(&mut c, t);
    assert!(c.action_target(id, "AX-HDFCBK").unwrap().is_none());
    unlock(&mut c, 60_000);
    assert!(c.action_target(id, "AX-HDFCBK").unwrap().is_none(), "open or locked");
}


#[test]
fn first_unlock_seals_legacy_data_and_move_out_restores_search() {
    let mut c = phone();
    let r = c.ingest_incoming(&sms("AX-ICICIB", "Your OTP is 551122 for login.", None), Some(1)).unwrap();
    let t = r.thread.thread_id;
    let db = c.store().connection();
    db.execute("INSERT INTO vault_threads(thread_id) VALUES (?1)", [t]).unwrap();
    assert!(c.vault_migration_pending().unwrap());
    assert!(locked(c.messages_page(t, None, None).unwrap_err()));

    unlock(&mut c, 60_000);
    assert!(!c.vault_migration_pending().unwrap());
    let n: i64 = c.store().connection().query_row(
        "SELECT COUNT(*) FROM messages_fts WHERE messages_fts MATCH '551122'", [], |r| r.get(0),
    ).unwrap();
    assert_eq!(n, 0);
    let plain: bool = c.store().connection().query_row(
        "SELECT body = '' AND search_extra = '' AND otp_json IS NULL FROM messages", [], |r| r.get(0),
    ).unwrap();
    assert!(plain);
    assert_eq!(c.messages_page(t, None, None).unwrap().messages[0].parsed.sms.body, "Your OTP is 551122 for login.");
    c.set_threads_vaulted(&[t], false).unwrap();
    assert_eq!(c.search("All", None, "551122", None).unwrap().len(), 1);
    assert!(c.store().vault_archive().unwrap().records.is_empty());
}

#[test]
fn locked_restore_is_held_and_resumes_after_unlock() {
    let mut c = phone();
    let r = c.ingest_incoming(&sms("AX-HDFCBK", BANK, None), Some(1)).unwrap();
    let thread = r.thread.thread_id;
    let file = c.backup_create("restore-pass-1").unwrap();
    move_in(&mut c, thread);
    let count_before = c.store().message_count().unwrap();

    let held = c
        .backup_restore_or_hold(
            Zeroizing::new(file.content.clone()),
            Zeroizing::new("restore-pass-1".into()),
        )
        .unwrap();
    assert!(held.is_none());

    // Still locked -> re-held.
    assert!(c.backup_restore_resume(true).unwrap().is_none());

    unlock(&mut c, 60_000);
    let resumed = c.backup_restore_resume(true).unwrap().unwrap();
    assert_eq!(resumed.ingest.inserted, 0);
    assert_eq!(resumed.ingest.skipped_existing, 1);
    assert_eq!(c.store().message_count().unwrap(), count_before);

    let consumed = c.backup_restore_resume(true).unwrap_err();
    assert!(consumed.to_string().contains("Choose the backup again"));

    // Hold again, then cancel with proceed=false.
    c.set_vault_session(0, None).unwrap();
    assert!(
        c.backup_restore_or_hold(
            Zeroizing::new(file.content.clone()),
            Zeroizing::new("restore-pass-1".into()),
        )
        .unwrap()
        .is_none()
    );
    assert!(c.backup_restore_resume(false).unwrap().is_none());
    let dropped = c.backup_restore_resume(true).unwrap_err();
    assert!(dropped.to_string().contains("Choose the backup again"));

    // Non-Android never holds on UNLOCK_TO_MERGE.
    let mut linux = Core::with_capabilities(
        Store::open_in_memory(330).unwrap(),
        Capabilities {
            platform: "linux",
            ..platform_capabilities()
        },
    );
    let lr = linux.ingest_incoming(&sms("AX-HDFCBK", BANK, None), Some(1)).unwrap();
    let lfile = linux.backup_create("restore-pass-1").unwrap();
    move_in(&mut linux, lr.thread.thread_id);
    let err = linux
        .backup_restore_or_hold(
            Zeroizing::new(lfile.content),
            Zeroizing::new("restore-pass-1".into()),
        )
        .unwrap_err();
    assert!(err.to_string().contains(sms_store::UNLOCK_TO_MERGE));
    assert!(linux.backup_restore_resume(true).unwrap_err().to_string().contains("Choose the backup again"));
}

#[test]
fn ambiguous_trade_restore_clears_held_restore_and_omits_vault_content() {
    let ts = 1_795_336_200_000_i64;
    let body = "Nothing parsed from this text";
    let mut src = phone();
    let r = src.ingest_incoming(&sms("AX-ZERDHA-T", body, Some(ts)), Some(30)).unwrap();
    let src_msg_id = r.notification.message.sms.id;
    let legacy = serde_json::json!({
        "stockTrades": [{
            "id": "st-amb-retry", "symbol": "INFY", "exchange": "NSE", "side": "BUY",
            "quantity": 5, "price": 1500, "fees": 0, "timestampMs": ts,
            "source": "sms", "sourceSmsId": src_msg_id
        }]
    }).to_string();
    src.import_legacy_portfolio(&legacy).unwrap();
    let file = src.backup_create("ambig-pass").unwrap();

    // Build target with two identical copies in threads 7 and 8 (thread 8 vaulted, thread 7 has an attachment).
    let mut st = Store::open_in_memory(330).unwrap();
    let raw = |id: i64, thread: i64| -> sms_types::RawSms {
        serde_json::from_value(serde_json::json!({
            "id": id, "threadId": thread, "simSlot": 0, "sender": "AX-ZERDHA-T",
            "body": body, "timestampMs": ts, "isKnownContact": false, "isOutgoing": false
        }))
        .unwrap()
    };
    st.ingest_batch(&[raw(10, 7), raw(20, 8)]).unwrap();
    st.connection()
        .execute(
            "INSERT INTO mms_parts(msg_id, seq, kind, content_type, size, data, thumb, display_ok)
             VALUES (10, 0, 'image', 'image/png', 3, x'010203', x'040506', 1)",
            [],
        )
        .unwrap();
    st.unlock_vault(&VAULT_KEY).unwrap();
    st.set_vaulted(&[8], true, &VAULT_KEY).unwrap();
    let mut target = Core::with_capabilities(
        st,
        Capabilities {
            platform: "android",
            can_send: true,
            read_only: false,
            ..platform_capabilities()
        },
    );
    target.set_vault_key([7u8; 32]);

    // Locked restore holds the backup; after unlock, resume hits typed AmbiguousTradeSource (count + day only) and clears the held restore.
    assert!(
        target
            .backup_restore_or_hold(
                Zeroizing::new(file.content.clone()),
                Zeroizing::new("ambig-pass".into()),
            )
            .unwrap()
            .is_none()
    );
    assert!(target.pending_restore_present_raw());
    unlock(&mut target, 60_000);
    let err = target.backup_restore_resume(true).unwrap_err();
    let (message, count, day, ordinary, vaulted) = match err {
        snipt_lib::error::RestoreError::AmbiguousTradeSource {
            message,
            count,
            day,
            ordinary,
            vaulted,
        } => (message, count, day, ordinary, vaulted),
        other => panic!("expected AmbiguousTradeSource, got {other:?}"),
    };
    assert!(!target.pending_restore_present_raw());
    assert_eq!((count, day.as_str(), ordinary, vaulted), (2, "22 Nov", 1, 1));
    assert_eq!(
        message,
        "This backup matches 2 copies of a message from 22 Nov: 1 in your chats and 1 in the Vault. Delete the copy you don't want there, then restore again.",
    );
    assert!(!message.contains("AX-ZERDHA-T"));
    assert!(!message.contains(body));
    assert!(!message.contains("Thread"));
    assert_eq!(target.store().message_count().unwrap(), 2);
    assert!(target.portfolio_data().unwrap().stock_trades.is_empty());

    // No automatic retry: resume fails until user taps Restore and chooses the backup again.
    let no_retry = target.backup_restore_resume(true).unwrap_err();
    assert!(no_retry.to_string().contains("Choose the backup again"));

    // User deletes one copy via the normal delete path, then picks the backup again.
    assert_eq!(target.delete_messages(&[10]).unwrap(), 1);
    let restored = target
        .backup_restore_or_hold(
            Zeroizing::new(file.content),
            Zeroizing::new("ambig-pass".into()),
        )
        .unwrap()
        .unwrap();
    assert_eq!(restored.ingest.inserted, 0);
    assert_eq!(restored.ingest.skipped_existing, 1);
    assert_eq!(target.store().message_count().unwrap(), 1);
    let trades = target.portfolio_data().unwrap().stock_trades;
    assert_eq!(trades.len(), 1);
    assert_eq!(trades[0].source_sms_id, Some(20));
}

#[test]
fn no_delete_path_keeps_a_held_restore() {
    let mut c = phone();
    let r = c.ingest_incoming(&sms("AX-HDFCBK", BANK, None), Some(1)).unwrap();
    let msg_id = r.notification.message.sms.id;
    let plain = c.ingest_incoming(&sms("+919800000002", "plain note", None), Some(2)).unwrap();
    let plain_id = plain.notification.message.sms.id;
    let file = c.backup_create("restore-pass-nodelete").unwrap();
    move_in(&mut c, r.thread.thread_id);

    // Hold a restore waiting for unlock.
    assert!(
        c.backup_restore_or_hold(
            Zeroizing::new(file.content.clone()),
            Zeroizing::new("restore-pass-nodelete".into()),
        )
        .unwrap()
        .is_none()
    );
    assert!(c.pending_restore_present_raw());

    // Cancelling clears/zeroizes synchronously before deletion.
    assert!(c.backup_restore_resume(false).unwrap().is_none());
    assert!(!c.pending_restore_present_raw());

    // Even if a delete is invoked directly while a restore is held, the hold is cleared first.
    assert!(
        c.backup_restore_or_hold(
            Zeroizing::new(file.content.clone()),
            Zeroizing::new("restore-pass-nodelete".into()),
        )
        .unwrap()
        .is_none()
    );
    assert!(c.pending_restore_present_raw());
    assert!(locked(c.reserve_delete(&[msg_id]).unwrap_err()));
    assert!(!c.pending_restore_present_raw());

    assert!(
        c.backup_restore_or_hold(
            Zeroizing::new(file.content),
            Zeroizing::new("restore-pass-nodelete".into()),
        )
        .unwrap()
        .is_none()
    );
    assert!(c.pending_restore_present_raw());
    let (reserved, busy) = c.reserve_delete(&[plain_id]).unwrap();
    assert_eq!((reserved, busy), (vec![plain_id], vec![]));
    assert!(!c.pending_restore_present_raw());
    c.release_delete(&[plain_id]);
    assert_eq!(c.delete_messages(&[plain_id]).unwrap(), 1);
    assert!(!c.pending_restore_present_raw());
}

#[test]
fn ordinary_ambiguous_restore_wording_and_vaulted_single_message_delete() {
    let ts = 1_795_336_200_000_i64;
    let body = "Nothing parsed from this text";
    let mut src = phone();
    let r = src.ingest_incoming(&sms("AX-ZERDHA-T", body, Some(ts)), Some(30)).unwrap();
    let src_msg_id = r.notification.message.sms.id;
    let legacy = serde_json::json!({
        "stockTrades": [{
            "id": "st-amb-ordinary", "symbol": "INFY", "exchange": "NSE", "side": "BUY",
            "quantity": 5, "price": 1500, "fees": 0, "timestampMs": ts,
            "source": "sms", "sourceSmsId": src_msg_id
        }]
    }).to_string();
    src.import_legacy_portfolio(&legacy).unwrap();
    let file = src.backup_create("ambig-plain-pass").unwrap();

    let mut st = Store::open_in_memory(330).unwrap();
    let raw = |id: i64, thread: i64| -> sms_types::RawSms {
        serde_json::from_value(serde_json::json!({
            "id": id, "threadId": thread, "simSlot": 0, "sender": "AX-ZERDHA-T",
            "body": body, "timestampMs": ts, "isKnownContact": false, "isOutgoing": false
        }))
        .unwrap()
    };
    st.ingest_batch(&[raw(10, 7), raw(20, 8)]).unwrap();
    let mut target = Core::with_capabilities(
        st,
        Capabilities {
            platform: "android",
            can_send: true,
            read_only: false,
            ..platform_capabilities()
        },
    );
    target.set_vault_key([7u8; 32]);

    let err = target
        .backup_restore_or_hold(
            Zeroizing::new(file.content.clone()),
            Zeroizing::new("ambig-plain-pass".into()),
        )
        .unwrap_err();
    match err {
        snipt_lib::error::RestoreError::AmbiguousTradeSource {
            message,
            count,
            day,
            ordinary,
            vaulted,
        } => {
            assert_eq!((count, day.as_str(), ordinary, vaulted), (2, "22 Nov", 2, 0));
            assert_eq!(
                message,
                "This backup matches 2 copies of a message from 22 Nov. Open that conversation, delete the copy you don't want, then restore again.",
            );
            assert!(!message.contains("AX-ZERDHA-T"));
            assert!(!message.contains(body));
            assert!(!message.contains("Vault"));
        }
        other => panic!("expected AmbiguousTradeSource, got {other:?}"),
    }

    // Encrypted backup copy matching two ordinary local copies must still classify as all-ordinary (ignores backup encryption).
    move_in(&mut src, r.thread.thread_id);
    let enc_file = src.backup_create("ambig-enc-pass").unwrap();
    unlock(&mut target, 60_000);
    let err_enc_on_ordinary = target
        .backup_restore_or_hold(
            Zeroizing::new(enc_file.content),
            Zeroizing::new("ambig-enc-pass".into()),
        )
        .unwrap_err();
    match err_enc_on_ordinary {
        snipt_lib::error::RestoreError::AmbiguousTradeSource {
            message,
            count,
            day,
            ordinary,
            vaulted,
        } => {
            assert_eq!((count, day.as_str(), ordinary, vaulted), (2, "22 Nov", 2, 0));
            assert_eq!(
                message,
                "This backup matches 2 copies of a message from 22 Nov. Open that conversation, delete the copy you don't want, then restore again.",
            );
            assert!(!message.contains("Vault"));
        }
        other => panic!("expected AmbiguousTradeSource, got {other:?}"),
    }

    // Both local copies vaulted -> Vault wording, ordinary = 0, vaulted = 2.
    target.set_threads_vaulted(&[7, 8], true).unwrap();
    let err_all_vaulted = target
        .backup_restore_or_hold(
            Zeroizing::new(file.content),
            Zeroizing::new("ambig-plain-pass".into()),
        )
        .unwrap_err();
    match err_all_vaulted {
        snipt_lib::error::RestoreError::AmbiguousTradeSource {
            message,
            count,
            day,
            ordinary,
            vaulted,
        } => {
            assert_eq!((count, day.as_str(), ordinary, vaulted), (2, "22 Nov", 0, 2));
            assert_eq!(
                message,
                "This backup matches 2 copies of a vaulted message from 22 Nov. Open the Vault, delete the copy you don't want, then restore again.",
            );
            assert!(!message.contains("AX-ZERDHA-T"));
            assert!(!message.contains(body));
        }
        other => panic!("expected AmbiguousTradeSource, got {other:?}"),
    }

    // Vaulted single-message delete: refused while locked; once reserved while unlocked,
    // locking before finish does not fail the store delete.
    let mut c = phone();
    let r1 = c.ingest_incoming(&sms("AX-HDFCBK", BANK, Some(ts)), Some(1)).unwrap();
    let r2 = c.ingest_incoming(&sms("AX-HDFCBK", "Second vaulted alert", Some(ts + 1000)), Some(2)).unwrap();
    let (tid, m1, m2) = (r1.thread.thread_id, r1.notification.message.sms.id, r2.notification.message.sms.id);
    assert_eq!(r2.thread.thread_id, tid);
    move_in(&mut c, tid);

    assert!(locked(c.reserve_delete(&[m1]).unwrap_err()));
    assert!(locked(c.delete_messages(&[m1]).unwrap_err()));
    assert!(c.delete_reserved(&[m1]).is_err());
    assert_eq!(c.store().message_count().unwrap(), 2);

    unlock(&mut c, 60_000);
    let (reserved, busy) = c.reserve_delete(&[m1]).unwrap();
    assert_eq!((reserved, busy), (vec![m1], vec![]));
    // Vault locks after Android deleted the provider row: finishing the reserved delete still succeeds.
    c.set_vault_session(0, None).unwrap();
    assert_eq!(c.delete_reserved(&[m1]).unwrap(), 1);
    c.release_delete(&[m1]);
    assert_eq!(c.store().message_count().unwrap(), 1);
    assert_eq!(c.vault_thread_ids().unwrap(), vec![tid]);

    unlock(&mut c, 60_000);
    assert_eq!(c.messages_page(tid, None, None).unwrap().messages.len(), 1);

    // Deleting the last message cleans up the empty vault thread too.
    assert_eq!(c.delete_messages(&[m2]).unwrap(), 1);
    assert_eq!(c.store().message_count().unwrap(), 0);
    assert!(c.vault_thread_ids().unwrap().is_empty());
}

#[test]
fn held_restore_is_cleared_at_deadline_without_resume() {
    let mut c = phone();
    let r = c.ingest_incoming(&sms("AX-HDFCBK", BANK, None), Some(1)).unwrap();
    let file = c.backup_create("restore-pass-ttl").unwrap();
    move_in(&mut c, r.thread.thread_id);

    c.set_restore_hold_ttl_ms(60);
    assert!(
        c.backup_restore_or_hold(
            Zeroizing::new(file.content),
            Zeroizing::new("restore-pass-ttl".into()),
        )
        .unwrap()
        .is_none()
    );
    assert!(c.pending_restore_present_raw());

    // Stay idle without calling resume: scheduled timer clears/zeroizes the hold.
    std::thread::sleep(std::time::Duration::from_millis(150));
    assert!(!c.pending_restore_present_raw());

    let err = c.backup_restore_resume(true).unwrap_err();
    assert!(err.to_string().contains("Choose the backup again"));
}
