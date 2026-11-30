//! The Rust core enforces the message vault: a vaulted thread is not readable, openable, writable-to
//! (through the webview path) or visible in finance while the native vault session is closed.
//! The session is opened only by `Core::set_vault_session` (the JNI bridge), never by a UI flag.

use sms_store::{IncomingSms, OutgoingSms, Store};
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
    c.set_threads_vaulted(&[b], true).unwrap();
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

    c.set_vault_session(60_000);
    assert!(c.get_thread(b).unwrap().is_some());
    assert_eq!(c.messages_page(b, None, None).unwrap().messages.len(), 1);

    c.set_vault_session(0);
    assert!(locked(c.messages_page(b, None, None).unwrap_err()));
}

#[test]
fn an_expired_session_is_closed() {
    let (mut c, b, _) = setup();
    c.set_vault_session(1);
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

    c.set_vault_session(60_000);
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
    c.set_threads_vaulted(&[t], true).unwrap();
    let vault = c.finance_summary(false).unwrap().vault_locked.unwrap();
    assert_eq!(vault.items, 1);
    assert_eq!((vault.today.debit, vault.week.debit, vault.month.debit), (0.0, 0.0, 0.0));
    assert_eq!(vault.all.debit, 250.0);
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
    c.set_vault_session(60_000);
    assert!(c.queue_outgoing(&by_address).is_ok());
}

#[test]
fn leaving_the_vault_needs_the_session() {
    let (mut c, b, _) = setup();
    assert!(locked(c.set_threads_vaulted(&[b], false).unwrap_err()));
    assert_eq!(c.vault_thread_ids().unwrap(), vec![b]);
    c.set_vault_session(60_000);
    c.set_threads_vaulted(&[b], false).unwrap();
    assert!(c.vault_thread_ids().unwrap().is_empty());
}

#[test]
fn attachments_of_a_vaulted_thread_are_refused_while_locked() {
    let (mut c, b, o) = setup();
    let ids = |c: &Core, t: i64| -> i64 {
        c.store()
            .connection()
            .query_row("SELECT id FROM messages WHERE thread_id = ?1", [t], |r| {
                r.get(0)
            })
            .unwrap()
    };
    let (bm, om) = (ids(&c, b), ids(&c, o));
    for (part, msg) in [(1_i64, bm), (2, om)] {
        c.store()
            .connection()
            .execute(
                "INSERT INTO mms_parts(part_id, msg_id, seq, kind, content_type, size, data, thumb, display_ok)
                 VALUES (?1, ?2, 0, 'image', 'image/png', 3, x'010203', x'040506', 1)",
                [part, msg],
            )
            .unwrap();
    }
    assert!(locked(c.mms_image(1, false).unwrap_err()));
    assert!(locked(c.mms_image(1, true).unwrap_err()));
    assert!(c.mms_image(2, false).is_ok());
    c.set_vault_session(60_000);
    assert!(c.mms_image(1, false).is_ok());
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
    // The stored message is intact for the unlocked vault; a stale "Copy code" action gets nothing.
    assert_eq!(c.otp_code(n.message.sms.id).unwrap(), None);
    c.set_vault_session(60_000);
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
    c.set_threads_vaulted(&[t], true).unwrap();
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
    c.set_vault_session(60_000);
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
fn backup_leaves_out_a_locked_vault_and_includes_it_once_unlocked() {
    let (mut c, b, o) = setup();
    let locked_file = c.backup_create("pass-phrase-1").unwrap();
    assert_eq!(locked_file.vault_excluded, 1);
    let plain = sms_crypto::restore_encrypted_backup(&locked_file.content, "pass-phrase-1").unwrap();
    assert!(plain.messages.iter().all(|m| m.body != BANK), "no vaulted text in the file");
    assert!(plain.vault_thread_ids.is_empty());
    assert_eq!(plain.messages.len(), 1);
    assert!(c.get_thread(o).unwrap().is_some());

    c.set_vault_session(60_000);
    let open_file = c.backup_create("pass-phrase-2").unwrap();
    assert_eq!(open_file.vault_excluded, 0);
    let plain = sms_crypto::restore_encrypted_backup(&open_file.content, "pass-phrase-2").unwrap();
    assert!(plain.messages.iter().any(|m| m.body == BANK));
    assert_eq!(plain.vault_thread_ids, vec![b]);
}

#[test]
fn portfolio_trades_from_a_vaulted_message_lose_the_raw_text_while_locked() {
    let mut c = phone();
    let t = trade_sms(&mut c, now());
    assert!(c.portfolio_data().unwrap().stock_trades[0].source_body.is_some());
    c.set_threads_vaulted(&[t], true).unwrap();
    let hidden = c.portfolio_data().unwrap();
    assert_eq!(hidden.stock_trades.len(), 1, "the holding stays");
    assert!(hidden.stock_trades[0].source_body.is_none());
    assert_eq!(hidden.stock_trades[0].quantity, 5.0);
    let file = c.backup_create("pass-phrase-3").unwrap();
    let plain = sms_crypto::restore_encrypted_backup(&file.content, "pass-phrase-3").unwrap();
    assert!(plain.portfolio.unwrap().stock_trades.is_empty());
    c.set_vault_session(60_000);
    assert!(c.portfolio_data().unwrap().stock_trades[0].source_body.is_some());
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
    c.set_vault_session(60_000);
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
    c.set_threads_vaulted(&[t], true).unwrap();
    assert!(c.action_target(id, "AX-HDFCBK").unwrap().is_none());
    c.set_vault_session(60_000);
    assert!(c.action_target(id, "AX-HDFCBK").unwrap().is_none(), "open or locked");
}
