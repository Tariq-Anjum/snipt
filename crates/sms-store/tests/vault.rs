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

const TRADE: &str =
    "NSE trade executed. BOUGHT 5 shares of PRIVSTOCK on NSE at avg price INR 1500 via Zerodha.";
const BROKER: &str = "AX-ZERODHA-T";

fn trade_db(name: &str) -> std::path::PathBuf {
    let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    std::env::temp_dir().join(format!("snipt-{name}-{}-{nonce}.sqlite", std::process::id()))
}

#[test]
fn older_trade_id_keeps_its_message_link_when_imported_then_vaulted() {
    let path = trade_db("legacy-import");
    let mut s = Store::open(&path, 330).unwrap();
    let message = sms(31, 7, BROKER, "Broker alert with an older trade format.");
    s.ingest_batch(std::slice::from_ref(&message)).unwrap();
    let legacy = serde_json::json!({"stockTrades": [{
        "id": "st-legacy", "symbol": "PRIVSTOCK", "exchange": "NSE", "side": "BUY",
        "quantity": 5, "price": 1500, "fees": 0, "timestampMs": message.timestamp_ms,
        "source": "sms", "sourceSmsId": message.id, "sourceBody": message.body,
        "note": "PRIVATE TRADE NOTE"
    }]}).to_string();
    assert_eq!(s.import_legacy_portfolio(&legacy, message.timestamp_ms).unwrap().imported, 1);
    let expected = s.portfolio_data().unwrap().stock_trades;
    assert_eq!(expected[0].source_sms_id, Some(message.id));
    let key = [57; 32];
    s.unlock_vault(&key).unwrap();
    assert!(!s.set_vaulted(&[7], true, &key).unwrap().database_cleanup_failed);
    assert!(s.portfolio_data().unwrap().stock_trades.is_empty());
    assert_eq!(s.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades, expected);
    let late_import = legacy.replace("st-legacy", "st-second");
    s.import_legacy_portfolio(&late_import, message.timestamp_ms).unwrap();
    s.import_legacy_portfolio(&late_import, message.timestamp_ms).unwrap();
    assert!(s.portfolio_data().unwrap().stock_trades.is_empty());
    assert_eq!(s.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades.len(), 2);
    for file in [&path, &path.with_extension("sqlite-wal")] {
        let bytes = std::fs::read(file).unwrap();
        for secret in ["PRIVSTOCK", "PRIVATE TRADE NOTE", message.body.as_str()] {
            assert!(!bytes.windows(secret.len()).any(|part| part == secret.as_bytes()));
        }
    }
    drop(s);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn older_trade_import_matches_raw_sms_when_the_saved_message_id_is_stale() {
    let mut s = Store::open_in_memory(330).unwrap();
    let message = sms(3, 7, BROKER, "Broker alert with an older trade format.");
    s.ingest_batch(std::slice::from_ref(&message)).unwrap();
    let legacy = serde_json::json!({"stockTrades": [{
        "id": "st-legacy", "symbol": "PRIVSTOCK", "exchange": "NSE", "side": "BUY",
        "quantity": 5, "price": 1500, "fees": 0, "timestampMs": message.timestamp_ms,
        "source": "sms", "sourceSmsId": 999, "sourceBody": message.body,
        "sender": BROKER, "note": "PRIVATE TRADE NOTE"
    }]}).to_string();
    assert_eq!(s.import_legacy_portfolio(&legacy, message.timestamp_ms).unwrap().imported, 1);
    let data = s.portfolio_data().unwrap();
    let trade = data.stock_trades.iter().find(|trade| trade.id == "st-legacy").unwrap();
    assert_eq!(trade.source_sms_id, Some(message.id));
}

#[test]
fn upgrade_repairs_an_imported_trade_whose_message_is_already_encrypted() {
    let path = trade_db("legacy-repair");
    let key = [57; 32];
    let mut s = Store::open(&path, 330).unwrap();
    s.ingest_batch(&[sms(1, 1, BROKER, TRADE)]).unwrap();
    s.unlock_vault(&key).unwrap();
    s.set_vaulted(&[1], true, &key).unwrap();
    s.connection().execute_batch(
        "INSERT INTO stock_trades (id, symbol, exchange, side, quantity, price_per_share,
            charges, broker, timestamp_ms, source, note)
         VALUES ('st-legacy', 'PRIVSTOCK', 'NSE', 'BUY', 5, 1500,
            0, 'Zerodha', 1795336200001, 'manual', 'PRIVATE TRADE NOTE'),
            ('trd-user-entry', 'MANUAL', 'NSE', 'BUY', 1, 100,
            0, 'Manual', 1795336200001, 'manual', NULL);
         PRAGMA user_version = 15;",
    ).unwrap();
    drop(s);

    let mut s = Store::open(&path, 330).unwrap();
    assert!(s.vault_migration_pending().unwrap());
    assert_eq!(s.portfolio_data().unwrap().stock_trades[0].id, "trd-user-entry");
    assert_eq!(s.portfolio_data().unwrap().stock_trades.len(), 1);
    s.unlock_vault(&key).unwrap();
    assert!(!s.vault_migration_pending().unwrap());
    assert_eq!(s.portfolio_data().unwrap().stock_trades.len(), 1);
    let trades = s.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades;
    assert_eq!(trades.len(), 3);
    let repaired = trades.iter().find(|trade| trade.id == "st-legacy").unwrap();
    assert_eq!(repaired.source_sms_id, Some(1));
    assert_eq!(repaired.note.as_deref(), Some("PRIVATE TRADE NOTE"));
    for file in [&path, &path.with_extension("sqlite-wal")] {
        let bytes = std::fs::read(file).unwrap();
        assert!(!bytes.windows(b"PRIVATE TRADE NOTE".len()).any(|part| part == b"PRIVATE TRADE NOTE"));
    }
    drop(s);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn vault_encrypts_the_full_trade_on_move_and_locked_delivery() {
    let path = trade_db("vault");
    let mut s = Store::open(&path, 330).unwrap();
    let key = [57; 32];
    s.ingest_batch(&[sms(1, 1, BROKER, TRADE)]).unwrap();
    let expected = s.portfolio_data().unwrap().stock_trades;
    assert_eq!(expected[0].symbol, "PRIVSTOCK");
    s.unlock_vault(&key).unwrap();
    let moved = s.set_vaulted(&[1], true, &key).unwrap();
    assert_eq!(moved.message_ids, [1]);
    assert!(!moved.database_cleanup_failed);

    s.ingest_batch(&[sms(2, 1, BROKER, TRADE)]).unwrap();
    assert!(s.portfolio_data().unwrap().stock_trades.is_empty());
    assert!(s.portfolio_data_with_vault(Some(&[58; 32])).unwrap().stock_trades.is_empty());
    let opened = s.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades;
    assert_eq!(opened.len(), 2);
    assert_eq!(opened[0], expected[0]);
    assert_eq!(opened[1].source_body.as_deref(), Some(TRADE));
    assert!(s.vault_archive().unwrap().records[&2].trades.as_ref().unwrap().drop_box);

    for file in [&path, &path.with_extension("sqlite-wal")] {
        let bytes = std::fs::read(file).unwrap();
        assert!(!bytes.windows(b"PRIVSTOCK".len()).any(|data| data == b"PRIVSTOCK"));
    }

    s.set_vaulted(&[1], false, &key).unwrap();
    assert_eq!(s.portfolio_data().unwrap().stock_trades, opened);
    drop(s);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn older_vaulted_trades_are_sealed_on_db_upgrade_without_the_pin() {
    let path = trade_db("legacy");
    let key = [57; 32];
    let mut s = Store::open(&path, 330).unwrap();
    s.ingest_batch(&[sms(1, 1, BROKER, TRADE)]).unwrap();
    s.unlock_vault(&key).unwrap();
    s.set_vaulted(&[1], true, &key).unwrap();
    s.connection().execute_batch(
        "ALTER TABLE messages DROP COLUMN vault_trades;
         INSERT INTO stock_trades (id, symbol, exchange, side, quantity, price_per_share,
            charges, broker, timestamp_ms, source, source_sms_id, hidden)
         VALUES ('sms-trd-1-PRIVSTOCK', 'PRIVSTOCK', 'NSE', 'BUY', 5, 1500,
            0, 'Zerodha', 1795336200001, 'sms', 1, 1);
         PRAGMA user_version = 14;",
    ).unwrap();
    drop(s);

    let mut s = Store::open(&path, 330).unwrap();
    assert!(s.portfolio_data().unwrap().stock_trades.is_empty());
    assert!(s.vault_archive().unwrap().records[&1].trades.as_ref().unwrap().drop_box);
    let trade = s.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades.remove(0);
    assert_eq!(trade.source_body.as_deref(), Some(TRADE));
    assert!(trade.hidden);
    s.set_vaulted(&[1], false, &key).unwrap();
    assert_eq!(s.portfolio_data().unwrap().stock_trades, [trade]);
    drop(s);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn busy_checkpoint_reports_cleanup_separately_from_the_committed_move() {
    let path = trade_db("busy");
    let key = [57; 32];
    let mut s = Store::open(&path, 330).unwrap();
    s.ingest_batch(&[sms(1, 1, BROKER, TRADE)]).unwrap();
    s.unlock_vault(&key).unwrap();
    s.connection().busy_timeout(std::time::Duration::ZERO).unwrap();
    let reader = rusqlite::Connection::open(&path).unwrap();
    reader.execute_batch("BEGIN; SELECT body FROM messages;").unwrap();

    let moved = s.set_vaulted(&[1], true, &key).unwrap();
    assert_eq!(moved.message_ids, [1]);
    assert!(moved.database_cleanup_failed);
    assert_eq!(s.vault_thread_ids().unwrap(), [1]);
    assert!(s.portfolio_data().unwrap().stock_trades.is_empty());
    assert!(s.vault_migration_pending().unwrap());

    drop(reader);
    s.unlock_vault(&key).unwrap();
    assert!(!s.vault_migration_pending().unwrap());
    drop(s);
    std::fs::remove_file(path).unwrap();
}
