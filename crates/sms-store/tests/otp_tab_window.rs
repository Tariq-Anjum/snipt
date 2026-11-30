//! A bank thread that sends an OTP stays a Banking thread: it is listed in the OTP tab only while the OTP is
//! inside the 15 minute window, then goes back to the tab of its latest non-OTP message.

use sms_engine::inbox::InboxFilter;
use sms_store::Store;
use sms_types::{InboxTab, RawSms};

fn sms(id: i64, sender: &str, body: &str, ts: i64) -> RawSms {
    serde_json::from_value(serde_json::json!({
        "id": id, "threadId": 1, "simSlot": 0, "sender": sender, "body": body,
        "timestampMs": ts, "isKnownContact": false, "isOutgoing": false
    }))
    .unwrap()
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

fn listed(store: &Store, tab: InboxTab) -> Vec<i64> {
    let page = store.threads_page(InboxFilter::Tab(tab), None, None, 50).unwrap();
    page.threads.iter().map(|t| t.thread_id).collect()
}

fn bank_thread_with_otp_at(otp_age_ms: i64) -> Store {
    let now = now_ms();
    let alert = "INR 450.00 debited from A/c XX1024 on 01-12-26 to VPA shop@upi. Ref 123456789012.";
    let otp = "482913 is your OTP for NetBanking login. Do not share it with anyone.";
    let mut store = Store::open_in_memory(330).unwrap();
    store
        .ingest_batch(&[
            sms(1, "AX-HDFCBK-S", alert, now - 3_600_000),
            sms(2, "AX-HDFCBK-S", otp, now - otp_age_ms),
        ])
        .unwrap();
    store
}

#[test]
fn a_fresh_otp_lists_the_bank_thread_under_otp() {
    let s = bank_thread_with_otp_at(60_000);
    assert_eq!(listed(&s, InboxTab::Otp), vec![1]);
    assert!(listed(&s, InboxTab::Banking).is_empty());
    let counts = s.inbox_counts(None).unwrap();
    assert_eq!(counts.tabs[&InboxTab::Otp], 1);
    assert_eq!(counts.tabs[&InboxTab::Banking], 0);
}

#[test]
fn after_the_window_the_bank_thread_is_banking_again() {
    let s = bank_thread_with_otp_at(20 * 60_000);
    assert_eq!(listed(&s, InboxTab::Banking), vec![1]);
    assert!(listed(&s, InboxTab::Otp).is_empty());
    let counts = s.inbox_counts(None).unwrap();
    assert_eq!(counts.tabs[&InboxTab::Banking], 1);
    assert_eq!(counts.tabs[&InboxTab::Otp], 0);
    assert_eq!(counts.tabs[&InboxTab::All], 1);
}

#[test]
fn a_sender_that_only_sends_otps_stays_in_the_otp_tab() {
    let now = now_ms();
    let mut s = Store::open_in_memory(330).unwrap();
    s.ingest_batch(&[sms(1, "AX-HDFCBK-S", "482913 is your OTP for NetBanking login. Do not share it with anyone.", now - 3_600_000)])
        .unwrap();
    assert_eq!(listed(&s, InboxTab::Otp), vec![1]);
}
