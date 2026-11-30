//! Vaulted threads stay stored but never show up in lists, counts, search, OTP or reminders; a new
//! message does not bring them back; a restore carries the membership over.

use sms_engine::inbox::InboxFilter;
use sms_store::{RestoreInput, Store};
use sms_types::{InboxTab, RawSms};

fn sms(id: i64, thread: i64, sender: &str, body: &str) -> RawSms {
    serde_json::from_value(serde_json::json!({
        "id": id, "threadId": thread, "simSlot": 0, "sender": sender, "body": body,
        "timestampMs": 1_795_336_200_000_i64 + id, "isKnownContact": false, "isOutgoing": false
    }))
    .unwrap()
}

fn store() -> Store {
    let mut store = Store::open_in_memory(330).unwrap();
    store
        .ingest_batch(&[
            sms(1, 1, "AX-TESTBK-T", "Your sign-in OTP is 456210."),
            sms(2, 2, "VM-FKART-T", "Your order has been delivered."),
            sms(3, 3, "AX-TESTBK-T", "INR 50 credited to A/c XX1024."),
        ])
        .unwrap();
    store
}

fn listed(store: &Store, filter: InboxFilter) -> Vec<i64> {
    let page = store.threads_page(filter, None, None, 50).unwrap();
    page.threads.iter().map(|t| t.thread_id).collect()
}

#[test]
fn vaulted_thread_leaves_every_list_and_comes_back() {
    let mut s = store();
    s.set_vaulted(&[1, 3, 999], true).unwrap();
    assert_eq!(s.vault_thread_ids().unwrap(), vec![1, 3], "unknown ids are ignored");
    assert_eq!(listed(&s, InboxFilter::All), vec![2]);
    assert!(listed(&s, InboxFilter::Tab(InboxTab::Banking)).is_empty());
    assert!(s.search(InboxFilter::All, None, "credited", 50).unwrap().is_empty());
    assert!(s.search_page(InboxFilter::All, None, "", 0, 50).unwrap().len() == 1);
    let counts = s.inbox_counts(None).unwrap();
    assert_eq!(counts.tabs[&InboxTab::All], 1);
    assert_eq!(counts.tabs[&InboxTab::Otp], 0);
    assert!(counts.latest_otp_ts.is_none());
    assert_eq!(counts.filters.all, 1);
    assert!(s.otp_items(1_795_336_300_000).unwrap().is_empty());
    assert!(s.thread(1).unwrap().is_some(), "the row itself is still readable by id");

    // A new message in a vaulted thread does not reveal it.
    s.ingest_batch(&[sms(4, 3, "AX-TESTBK-T", "INR 75 credited to A/c XX1024.")]).unwrap();
    assert_eq!(listed(&s, InboxFilter::All), vec![2]);

    s.set_vaulted(&[1, 3], false).unwrap();
    assert!(s.vault_thread_ids().unwrap().is_empty());
    assert_eq!(listed(&s, InboxFilter::All), vec![3, 2, 1]);
}

#[test]
fn search_pages_through_every_match() {
    let mut s = Store::open_in_memory(330).unwrap();
    let messages: Vec<RawSms> = (1..=7).map(|i| sms(i, i, "AX-TESTBK-T", "INR 10 credited to A/c XX1024.")).collect();
    s.ingest_batch(&messages).unwrap();
    let mut ids = Vec::new();
    for offset in [0, 3, 6] {
        let page = s.search_page(InboxFilter::All, None, "credited", offset, 3).unwrap();
        ids.extend(page.iter().map(|t| t.thread_id));
    }
    assert_eq!(ids, vec![7, 6, 5, 4, 3, 2, 1]);
}

#[test]
fn restore_carries_vault_membership_over() {
    let source = store();
    let messages = source.all_messages().unwrap();
    let mut target = Store::open_in_memory(330).unwrap();
    let out = target
        .restore_merge(&RestoreInput {
            messages: &messages,
            vault_thread_ids: &[3, 12345],
            ..Default::default()
        })
        .unwrap();
    assert_eq!(out.vault_threads, 1, "ids that match no restored thread are dropped");
    assert_eq!(target.vault_thread_ids().unwrap(), vec![3]);
    assert_eq!(listed(&target, InboxFilter::All), vec![2, 1]);
}
