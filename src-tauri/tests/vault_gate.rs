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
fn finance_keeps_amounts_but_hides_vaulted_text_while_locked() {
    let (mut c, b, _) = setup();
    let hidden = c.finance_summary(false).unwrap();
    let row = hidden
        .transactions
        .iter()
        .find(|t| t.thread_id == b)
        .expect("the vaulted debit is still counted");
    assert_eq!(row.txn.amount, 4321.0);
    assert!(row.body.is_empty());
    assert_eq!(row.sender, "Vault");
    // The row cannot be opened either.
    assert!(locked(c.get_thread(row.thread_id).unwrap_err()));

    c.set_vault_session(60_000);
    let shown = c.finance_summary(false).unwrap();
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
