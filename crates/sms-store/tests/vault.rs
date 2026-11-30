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
    let key = [91; 32];
    s.unlock_vault(&key).unwrap();
    s.set_vaulted(&[1, 3, 999], true, &key).unwrap();
    assert_eq!(
        s.vault_thread_ids().unwrap(),
        vec![1, 3],
        "unknown ids are ignored"
    );
    assert_eq!(listed(&s, InboxFilter::All), vec![2]);
    assert!(listed(&s, InboxFilter::Tab(InboxTab::Banking)).is_empty());
    assert!(
        s.search(InboxFilter::All, None, "credited", 50)
            .unwrap()
            .is_empty()
    );
    assert!(
        s.search_page(InboxFilter::All, None, "", 0, 50)
            .unwrap()
            .len()
            == 1
    );
    let counts = s.inbox_counts(None).unwrap();
    assert_eq!(counts.tabs[&InboxTab::All], 1);
    assert_eq!(counts.tabs[&InboxTab::Otp], 0);
    assert!(counts.latest_otp_ts.is_none());
    assert_eq!(counts.filters.all, 1);
    assert!(s.otp_items(1_795_336_300_000).unwrap().is_empty());
    assert!(
        s.thread(1).unwrap().is_some(),
        "the row itself is still readable by id"
    );

    // A new message in a vaulted thread does not reveal it.
    s.ingest_batch(&[sms(4, 3, "AX-TESTBK-T", "INR 75 credited to A/c XX1024.")])
        .unwrap();
    assert_eq!(listed(&s, InboxFilter::All), vec![2]);

    s.set_vaulted(&[1, 3], false, &key).unwrap();
    assert!(s.vault_thread_ids().unwrap().is_empty());
    assert_eq!(listed(&s, InboxFilter::All), vec![3, 2, 1]);
}

#[test]
fn search_pages_through_every_match() {
    let mut s = Store::open_in_memory(330).unwrap();
    let messages: Vec<RawSms> = (1..=7)
        .map(|i| sms(i, i, "AX-TESTBK-T", "INR 10 credited to A/c XX1024."))
        .collect();
    s.ingest_batch(&messages).unwrap();
    let mut ids = Vec::new();
    for offset in [0, 3, 6] {
        let page = s
            .search_page(InboxFilter::All, None, "credited", offset, 3)
            .unwrap();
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
    assert_eq!(
        out.vault_threads, 1,
        "ids that match no restored thread are dropped"
    );
    assert_eq!(target.vault_thread_ids().unwrap(), vec![3]);
    assert_eq!(listed(&target, InboxFilter::All), vec![2, 1]);
}

#[test]
fn a_locked_mms_keeps_body_image_and_thumbnail_sealed_until_move_out() {
    let mut s = store();
    let key = [52; 32];
    s.unlock_vault(&key).unwrap();
    s.set_vaulted(&[1], true, &key).unwrap();
    let input = sms_store::IncomingSms {
        sender: "AX-TESTBK-T".into(),
        contact_name: None,
        body: "private mms text".into(),
        is_known_contact: false,
        sim_slot: 0,
        protocol: None,
        timestamp_ms: None,
    };
    let attachment = sms_store::AttachmentIn {
        seq: 0,
        content_type: "image/png".into(),
        name: Some("private image".into()),
        image_type: Some("image/png"),
        data: vec![1, 2, 3],
    };
    let (message, _, parts) = s
        .ingest_mms(&input, Some(101), &[attachment], None, 1_795_336_300_000)
        .unwrap();
    let part = parts[0].id;
    assert!(s.mms_set_thumb(part, &[4, 5, 6]).unwrap());
    let record = &s.vault_archive().unwrap().records[&message.id];
    assert!(record.record.drop_box && record.parts[0].record.drop_box);
    assert!(record.parts[0].thumb.as_ref().unwrap().drop_box);
    let clear: bool = s.connection().query_row(
        "SELECT name IS NULL AND data IS NULL AND thumb IS NULL FROM mms_parts WHERE part_id = ?1",
        [part], |r| r.get(0),
    ).unwrap();
    assert!(clear);
    assert!(s.mms_image(part, false).unwrap().is_none());
    assert_eq!(
        s.mms_image_with_vault(part, true, Some(&key))
            .unwrap()
            .unwrap()
            .1,
        [4, 5, 6]
    );
    s.set_vaulted(&[message.thread_id], false, &key).unwrap();
    assert_eq!(s.message(message.id).unwrap().unwrap().sms.body, input.body);
    assert_eq!(s.mms_image(part, false).unwrap().unwrap().1, [1, 2, 3]);
}

#[test]
fn ciphertext_is_bound_to_its_message_id() {
    let mut s = store();
    let key = [87; 32];
    s.unlock_vault(&key).unwrap();
    s.set_vaulted(&[1, 2], true, &key).unwrap();
    s.connection().execute(
        "UPDATE messages SET vault_record = (SELECT vault_record FROM messages WHERE id = 2) WHERE id = 1",
        [],
    ).unwrap();
    let mut message = s.message(1).unwrap().unwrap();
    assert!(s.reveal_message(&mut message, &key).is_err());
    assert!(s.set_vaulted(&[1], false, &key).is_err());
    assert_eq!(s.vault_thread_ids().unwrap(), [1, 2]);
}

#[test]
fn restored_mms_keeps_its_authenticated_ids_across_local_id_collisions() {
    let key = [66; 32];
    let mut source = store();
    source
        .unlock_vault_with_wrap(&key, Some("wrapped-test-key"))
        .unwrap();
    source
        .connection()
        .execute(
            "INSERT INTO mms_parts(msg_id, seq, kind, content_type, size, data, thumb, display_ok)
         VALUES (1, 0, 'image', 'image/png', 3, x'010203', x'040506', 1)",
            [],
        )
        .unwrap();
    source.set_vaulted(&[1], true, &key).unwrap();

    let archive = source.vault_archive().unwrap();
    assert_eq!(
        archive.keys[0].wrapped_data_key.as_deref(),
        Some("wrapped-test-key")
    );
    let messages = source.all_messages().unwrap();
    let mut target = store();
    let restored = target
        .restore_merge_with_vault(
            &RestoreInput {
                messages: &messages,
                vault_thread_ids: &[1],
                ..Default::default()
            },
            None,
            Some(&archive),
        )
        .unwrap();
    assert_eq!(restored.remapped_messages, 1);
    assert_eq!(restored.remapped_threads, 1);
    let thread = target.vault_thread_ids().unwrap()[0];
    let remapped = target.vault_archive().unwrap();
    let moved_id = *remapped.records.keys().next().unwrap();
    assert_ne!(moved_id, 1);
    assert_eq!(remapped.records[&moved_id], archive.records[&1]);
    target.unlock_vault(&key).unwrap();
    let part = target.mms_attachments(&[moved_id]).unwrap()[&moved_id][0].id;
    assert_eq!(
        target
            .mms_image_with_vault(part, true, Some(&key))
            .unwrap()
            .unwrap()
            .1,
        [4, 5, 6]
    );
    target.set_vaulted(&[thread], false, &key).unwrap();
    assert_eq!(target.mms_image(part, true).unwrap().unwrap().1, [4, 5, 6]);
}

#[test]
fn a_move_removes_plaintext_from_the_database_file_and_wal() {
    let dir = std::env::temp_dir().join(format!("snipt-vault-scrub-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("messages.db");
    let mut s = Store::open(&path, 330).unwrap();
    let body = "snipt vault file probe 04af6df42b5d";
    s.ingest_batch(&[sms(1, 1, "Test", body)]).unwrap();
    s.connection()
        .execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
        .unwrap();
    let contains = |path: &std::path::Path| {
        std::fs::read(path).is_ok_and(|bytes| {
            bytes
                .windows(body.len())
                .any(|part| part == body.as_bytes())
        })
    };
    assert!(contains(&path));
    let key = [27; 32];
    s.unlock_vault(&key).unwrap();
    s.set_vaulted(&[1], true, &key).unwrap();
    assert!(!contains(&path));
    assert!(!contains(&dir.join("messages.db-wal")));
    drop(s);
    std::fs::remove_dir_all(dir).unwrap();
}
