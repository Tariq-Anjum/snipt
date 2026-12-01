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

fn legacy_trade(message: &RawSms) -> serde_json::Value {
    serde_json::json!({
        "id": "st-legacy", "symbol": "PRIVSTOCK", "companyName": "PRIVSTOCK",
        "exchange": "NSE", "side": "BUY", "quantity": 5, "price": 1500, "fees": 0,
        "timestampMs": message.timestamp_ms, "broker": "Zerodha",
        "note": "Auto-parsed from broker/exchange SMS", "source": "sms",
        "sourceBody": message.body
    })
}

fn import_legacy_trade(s: &mut Store, trade: serde_json::Value, now: i64) -> (usize, usize) {
    let portfolio = serde_json::json!({"stockTrades": [trade]});
    let report = s.import_legacy_portfolio(&portfolio.to_string(), now).unwrap();
    (report.imported, report.skipped)
}

#[test]
fn legacy_sms_trade_with_a_different_timestamp_is_kept_while_locked() {
    let mut s = Store::open_in_memory(330).unwrap();
    let message = sms(1, 1, BROKER, TRADE);
    s.ingest_batch(std::slice::from_ref(&message)).unwrap();
    let native = s.portfolio_data().unwrap().stock_trades;
    assert_eq!(native.len(), 1);
    let key = [57; 32];
    s.unlock_vault(&key).unwrap();
    s.set_vaulted(&[1], true, &key).unwrap();

    let mut trade = legacy_trade(&message);
    trade["timestampMs"] = (message.timestamp_ms + 60_000).into();
    trade["sourceSmsId"] = message.id.into();
    trade["sourceBody"] = message.body.clone().into();
    assert_eq!(import_legacy_trade(&mut s, trade, message.timestamp_ms), (1, 0));
    assert!(s.portfolio_data().unwrap().stock_trades.is_empty());
    let trades = s.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades;
    assert_eq!(&trades[..1], native);
    assert_eq!((trades[1].id.as_str(), trades[1].source_sms_id), ("st-legacy", Some(1)));
}

#[test]
fn legacy_sms_trade_is_replaced_only_by_a_matching_trade_on_its_message() {
    let mut s = Store::open_in_memory(330).unwrap();
    let first = sms(1, 1, BROKER, TRADE);
    let mut second = sms(2, 1, BROKER, &TRADE.replace("BOUGHT 5", "BOUGHT 6"));
    second.timestamp_ms = first.timestamp_ms;
    s.ingest_batch(&[first.clone(), second]).unwrap();
    let native = s.portfolio_data().unwrap().stock_trades;
    assert_eq!(native.len(), 2);

    let mut trade = legacy_trade(&first);
    trade["sourceMessageId"] = first.id.into();
    assert_eq!(import_legacy_trade(&mut s, trade.clone(), first.timestamp_ms), (0, 0));
    assert_eq!(s.portfolio_data().unwrap().stock_trades, native);

    trade["id"] = native[0].id.clone().into();
    trade["quantity"] = 6.into();
    assert_eq!(import_legacy_trade(&mut s, trade, first.timestamp_ms), (1, 0));
    let trades = s.portfolio_data().unwrap().stock_trades;
    assert_eq!(&trades[..2], native);
    assert_eq!((trades[2].quantity, trades[2].source_sms_id), (6.0, Some(1)));
}

#[test]
fn legacy_sms_trade_survives_when_its_message_was_deleted() {
    let mut s = Store::open_in_memory(330).unwrap();
    let message = sms(1, 1, BROKER, "Trade details are available in the app.");
    s.ingest_batch(std::slice::from_ref(&message)).unwrap();
    s.delete_messages(&[message.id]).unwrap();
    let mut trade = legacy_trade(&message);
    trade["sourceSmsId"] = message.id.into();
    let report = s.import_legacy_portfolio(
        &serde_json::json!({"stockTrades": [trade]}).to_string(),
        message.timestamp_ms,
    ).unwrap();
    assert_eq!((report.imported, report.skipped, report.pending), (0, 0, 1));
    assert!(s.portfolio_data().unwrap().stock_trades.is_empty());
    let key = [57; 32];
    s.unlock_vault(&key).unwrap();
    assert!(s.portfolio_data().unwrap().stock_trades.is_empty());
    let trades = s.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades;
    assert_eq!((trades[0].id.as_str(), trades[0].source_sms_id), ("st-legacy", None));
    assert_eq!(trades[0].source, sms_types::stocks::TradeSource::Sms);
}

#[test]
fn legacy_sms_trade_without_a_rebuilt_trade_is_encrypted_while_locked() {
    let mut s = Store::open_in_memory(330).unwrap();
    let message = sms(1, 1, BROKER, "Trade details are available in the app.");
    s.ingest_batch(std::slice::from_ref(&message)).unwrap();
    let mut trade = legacy_trade(&message);
    trade["sourceSmsId"] = message.id.into();
    let payload = serde_json::json!({"stockTrades": [trade]}).to_string();
    s.connection().execute("INSERT INTO vault_threads(thread_id) VALUES (1)", []).unwrap();
    assert!(s.import_legacy_portfolio(&payload, message.timestamp_ms).is_err());

    let key = [57; 32];
    s.unlock_vault(&key).unwrap();
    assert_eq!(import_legacy_trade(&mut s, trade, message.timestamp_ms), (1, 0));
    assert!(s.portfolio_data().unwrap().stock_trades.is_empty());
    assert!(!s.connection().prepare("SELECT 1 FROM stock_trades").unwrap().exists([]).unwrap());
    let encrypted = s.vault_archive().unwrap().records[&1].trades.clone().unwrap();
    assert!(!serde_json::to_string(&encrypted).unwrap().contains("PRIVSTOCK"));
    let trades = s.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades;
    assert_eq!((trades[0].id.as_str(), trades[0].source_sms_id), ("st-legacy", Some(1)));
}

#[test]
fn two_legacy_imports_for_a_vaulted_message_leave_existing_trades_intact() {
    let mut s = Store::open_in_memory(330).unwrap();
    let message = sms(1, 1, BROKER, TRADE);
    s.ingest_batch(&[message.clone(), sms(2, 2, BROKER, TRADE)]).unwrap();
    let key = [57; 32];
    s.unlock_vault(&key).unwrap();
    s.set_vaulted(&[1], true, &key).unwrap();

    let mut trade = legacy_trade(&message);
    trade["id"] = "trd-user-entry".into();
    trade["source"] = "manual".into();
    let portfolio = serde_json::json!({"stockTrades": [trade]});
    assert_eq!(s.import_legacy_portfolio(&portfolio.to_string(), message.timestamp_ms).unwrap().imported, 1);
    let locked = s.portfolio_data().unwrap().stock_trades;
    let unlocked = s.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades;
    assert_eq!((locked.len(), unlocked.len()), (2, 3));

    trade["source"] = "sms".into();
    trade["id"] = "st-exact".into();
    trade["sourceSmsId"] = message.id.into();
    assert_eq!(import_legacy_trade(&mut s, trade.clone(), message.timestamp_ms), (1, 0));
    assert_eq!(s.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades, unlocked);
    trade["id"] = "st-second".into();
    trade["quantity"] = 6.into();
    assert_eq!(import_legacy_trade(&mut s, trade.clone(), message.timestamp_ms), (1, 0));
    import_legacy_trade(&mut s, trade, message.timestamp_ms);
    assert_eq!(s.portfolio_data().unwrap().stock_trades, locked);
    let revealed = s.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades;
    let (kept, rest): (Vec<_>, Vec<_>) = revealed.into_iter().partition(|trade| trade.id == "st-second");
    assert_eq!(kept.len(), 1);
    assert_eq!((kept[0].quantity, kept[0].source_sms_id), (6.0, Some(1)));
    assert_eq!(rest, unlocked);
}

#[test]
fn upgrade_keeps_manual_trades_and_removes_legacy_sms_duplicates() {
    let path = trade_db("legacy-cleanup");
    let key = [57; 32];
    let mut s = Store::open(&path, 330).unwrap();
    s.ingest_batch(&[sms(1, 1, BROKER, TRADE), sms(2, 2, BROKER, TRADE)]).unwrap();
    s.connection().execute(
        "INSERT INTO stock_trades(id,symbol,company_name,exchange,side,quantity,price_per_share,
                                  charges,broker,timestamp_ms,source,source_sms_id,raw_sms,note)
         VALUES ('st-mixed','PRIVSTOCK','PRIVSTOCK','NSE','BUY',5,1500,0,'Zerodha',1795336200001,'sms',1,?1,'Auto-parsed from broker/exchange SMS'),
                ('st-exact','PRIVSTOCK','PRIVSTOCK','NSE','BUY',5,1500,0,'Zerodha',1795336200002,'sms',2,?1,'Auto-parsed from broker/exchange SMS'),
                ('st-linked','PRIVSTOCK','PRIVSTOCK','NSE','BUY',6,1500,0,'Zerodha',1795336200002,'sms',2,?1,'Auto-parsed from broker/exchange SMS'),
                ('st-with-body','PRIVSTOCK',NULL,'NSE','BUY',5,1500,0,NULL,1795336200001,'manual',NULL,
                 'manual saved text',NULL),
                ('trd-user-entry','MANUAL',NULL,'NSE','BUY',1,100,0,NULL,1795336200001,'manual',NULL,NULL,NULL),
                ('st-manual','MANUAL',NULL,'NSE','BUY',1,200,0,NULL,1795336200001,'manual',NULL,NULL,NULL),
                ('manual-other','MANUAL',NULL,'NSE','BUY',1,300,0,NULL,1795336200001,'manual',NULL,'manual text',NULL);",
        [TRADE],
    ).unwrap();
    s.unlock_vault(&key).unwrap();
    s.set_vaulted(&[1], true, &key).unwrap();
    s.connection().execute_batch(
        "INSERT INTO meta(key,value) VALUES ('legacy_vault_trades','pending');
         PRAGMA user_version = 16;",
    ).unwrap();
    drop(s);

    let mut s = Store::open(&path, 330).unwrap();
    assert!(!s.vault_migration_pending().unwrap());
    let locked = s.portfolio_data().unwrap().stock_trades;
    let ids: Vec<_> = locked.iter().map(|trade| trade.id.as_str()).collect();
    assert_eq!(ids, ["st-with-body", "trd-user-entry", "st-manual", "manual-other", "sms-trd-2-PRIVSTOCK", "st-linked"]);
    assert_eq!(locked[0].source_body.as_deref(), Some("manual saved text"));
    let unlocked = s.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades;
    assert_eq!(unlocked.len(), 7);
    assert!(unlocked.iter().any(|trade| trade.id == "sms-trd-1-PRIVSTOCK"));
    s.set_vaulted(&[1], false, &key).unwrap();
    assert_eq!(s.portfolio_data().unwrap().stock_trades.len(), 7);
    drop(s);

    let bytes = std::fs::read(&path).unwrap();
    let removed = b"legacy_vault_trades";
    assert!(!bytes.windows(removed.len()).any(|part| part == removed));
    std::fs::remove_file(path).unwrap();
}

#[test]
fn upgrade_keeps_legacy_sms_trade_without_a_rebuilt_trade() {
    let path = trade_db("legacy-without-replacement");
    let key = [57; 32];
    let mut s = Store::open(&path, 330).unwrap();
    s.ingest_batch(&[sms(1, 1, BROKER, "Trade details are available in the app."),
        sms(2, 2, BROKER, TRADE)]).unwrap();
    s.connection().execute_batch(
        "INSERT INTO stock_trades (id, symbol, exchange, side, quantity, price_per_share,
                                  charges, timestamp_ms, source, source_sms_id, raw_sms)
         VALUES ('st-linked', 'LEGACYONLY', 'NSE', 'BUY', 5, 1500, 0, 1795336200001, 'sms', 1, 'linked trade raw copy'),
                ('st-unlinked', 'UNLINKED', 'NSE', 'BUY', 5, 1500, 0, 1795336200002, 'sms', NULL, NULL);
         PRAGMA user_version = 16;",
    ).unwrap();
    drop(s);

    let mut s = Store::open(&path, 330).unwrap();
    let trades = s.portfolio_data().unwrap().stock_trades;
    assert_eq!(trades.len(), 3);
    assert_eq!((trades[0].id.as_str(), trades[0].source_sms_id), ("st-linked", Some(1)));
    assert_eq!((trades[2].id.as_str(), trades[2].source_sms_id), ("st-unlinked", None));
    s.unlock_vault(&key).unwrap();
    assert!(!s.set_vaulted(&[1], true, &key).unwrap().database_cleanup_failed);
    assert_eq!(s.portfolio_data().unwrap().stock_trades, trades[1..]);
    assert!(s.vault_archive().unwrap().records[&1].trades.is_some());
    assert_eq!(s.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades, trades);
    drop(s);

    let bytes = std::fs::read(&path).unwrap();
    for text in ["LEGACYONLY", "linked trade raw copy"] {
        assert!(!bytes.windows(text.len()).any(|part| part == text.as_bytes()));
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn upgrade_preserves_an_older_encrypted_trade_batch_without_a_replacement() {
    use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
    use sms_crypto::message_vault::{drop_seal, seal};

    let path = trade_db("old-encrypted-trade-batch");
    let key = [57; 32];
    let mut s = Store::open(&path, 330).unwrap();
    let message = sms(1, 1, BROKER, TRADE);
    s.ingest_batch(std::slice::from_ref(&message)).unwrap();
    s.unlock_vault(&key).unwrap();
    s.set_vaulted(&[1], true, &key).unwrap();
    let mut record = s.vault_archive().unwrap().records[&1].trades.clone().unwrap();
    let mut aad = b"snipt/vault/record/v1".to_vec();
    aad.extend(record.message_id.to_be_bytes());
    aad.extend(record.thread_id.to_be_bytes());
    aad.extend(b"/trades");
    record.ciphertext = B64.encode(seal(&key, &aad, b"[]").unwrap());
    aad.extend(b"/legacy");
    let mut trade = legacy_trade(&message);
    trade["sourceSmsId"] = message.id.into();
    let batch = serde_json::to_vec(&[trade]).unwrap();
    record.legacy_trade_ciphertext = Some(B64.encode(drop_seal(&record.public, &aad, &batch).unwrap()));
    s.connection().execute("UPDATE messages SET vault_trades = ?1 WHERE id = 1",
        [serde_json::to_string(&record).unwrap()]).unwrap();
    s.connection().execute_batch("PRAGMA user_version = 16;").unwrap();
    drop(s);

    let mut s = Store::open(&path, 330).unwrap();
    assert!(s.portfolio_data().unwrap().stock_trades.is_empty());
    assert_eq!(s.vault_archive().unwrap().records[&1].trades.as_ref(), Some(&record));
    let trades = s.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades;
    assert_eq!(trades.len(), 1);
    assert_eq!((trades[0].id.as_str(), trades[0].source_sms_id), ("st-legacy", Some(1)));
    s.set_vaulted(&[1], false, &key).unwrap();
    assert_eq!(s.portfolio_data().unwrap().stock_trades, trades);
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

#[test]
fn rebuilt_trade_differing_only_in_fees_does_not_replace() {
    let path = trade_db("diff-fees");
    let key = [57; 32];
    let mut s = Store::open(&path, 330).unwrap();
    let m1 = sms(1, 1, BROKER, TRADE);
    let m2 = sms(2, 2, BROKER, TRADE);
    s.ingest_batch(&[m1.clone(), m2.clone()]).unwrap();
    s.connection().execute(
        "INSERT INTO stock_trades(id,symbol,company_name,exchange,side,quantity,price_per_share,
                                  charges,broker,timestamp_ms,source,source_sms_id,raw_sms,note)
         VALUES ('st-mig-fees','PRIVSTOCK','PRIVSTOCK','NSE','BUY',5,1500,25,'Zerodha',?1,'sms',1,?2,'Auto-parsed from broker/exchange SMS')",
        rusqlite::params![m1.timestamp_ms, TRADE],
    ).unwrap();
    s.connection().execute_batch("PRAGMA user_version = 16;").unwrap();
    drop(s);

    let mut s = Store::open(&path, 330).unwrap();
    let after_mig = s.portfolio_data().unwrap().stock_trades;
    assert!(after_mig.iter().any(|t| t.id == "st-mig-fees" && t.fees == 25.0));
    assert!(after_mig.iter().any(|t| t.id == "sms-trd-1-PRIVSTOCK" && t.fees == 0.0));

    let mut fee_diff = legacy_trade(&m2);
    fee_diff["id"] = "st-imp-fees".into();
    fee_diff["sourceSmsId"] = m2.id.into();
    fee_diff["fees"] = 12.5.into();
    assert_eq!(import_legacy_trade(&mut s, fee_diff, m2.timestamp_ms), (1, 0));

    s.unlock_vault(&key).unwrap();
    s.set_vaulted(&[2], true, &key).unwrap();
    let mut hidden_diff = legacy_trade(&m2);
    hidden_diff["id"] = "st-vault-hidden".into();
    hidden_diff["sourceSmsId"] = m2.id.into();
    hidden_diff["hidden"] = true.into();
    assert_eq!(import_legacy_trade(&mut s, hidden_diff, m2.timestamp_ms), (1, 0));

    let revealed = s.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades;
    assert!(revealed.iter().any(|t| t.id == "st-imp-fees" && t.fees == 12.5));
    assert!(revealed.iter().any(|t| t.id == "st-vault-hidden" && t.hidden));
    assert!(revealed.iter().any(|t| t.id == "sms-trd-2-PRIVSTOCK" && t.fees == 0.0 && !t.hidden));
    drop(s);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn id_collision_with_different_details_keeps_both() {
    let mut s = Store::open_in_memory(330).unwrap();
    let message = sms(1, 1, BROKER, TRADE);
    s.ingest_batch(std::slice::from_ref(&message)).unwrap();
    let key = [57; 32];

    let mut first = legacy_trade(&message);
    first["id"] = "trd-dup".into();
    first["source"] = "manual".into();
    first["fees"] = 10.into();
    let mut second = first.clone();
    second["fees"] = 20.into();
    let batch = serde_json::json!({"stockTrades": [first.clone(), second.clone()]}).to_string();
    let report = s.import_legacy_portfolio(&batch, message.timestamp_ms).unwrap();
    assert_eq!((report.imported, report.skipped, report.pending), (2, 0, 0));
    // Re-importing the exact same colliding batch skips both as duplicates.
    let retry = s.import_legacy_portfolio(&batch, message.timestamp_ms).unwrap();
    assert_eq!((retry.imported, retry.skipped, retry.pending), (0, 0, 0));
    let manual_dups: Vec<_> = s.portfolio_data().unwrap().stock_trades
        .into_iter().filter(|t| t.id == "trd-dup" || t.id.starts_with("trd-dup-")).collect();
    assert_eq!(manual_dups.len(), 2);
    assert_ne!(manual_dups[0].id, manual_dups[1].id);
    assert_eq!((manual_dups[0].fees, manual_dups[1].fees), (10.0, 20.0));

    // Same for pending unlinked SMS trades before any vault exists.
    let mut u1 = legacy_trade(&message);
    u1["id"] = "st-udup".into();
    u1["fees"] = 11.into();
    let mut u2 = u1.clone();
    u2["fees"] = 22.into();
    let unlinked_batch = serde_json::json!({"stockTrades": [u1, u2]}).to_string();
    let u_report = s.import_legacy_portfolio(&unlinked_batch, message.timestamp_ms).unwrap();
    assert_eq!((u_report.imported, u_report.skipped, u_report.pending), (0, 0, 2));
    let u_retry = s.import_legacy_portfolio(&unlinked_batch, message.timestamp_ms).unwrap();
    assert_eq!((u_retry.imported, u_retry.skipped, u_retry.pending), (0, 0, 0));

    // Same for encrypted legacy batches inside the vault (`open_trades`).
    s.unlock_vault(&key).unwrap();
    s.set_vaulted(&[1], true, &key).unwrap();
    let mut v1 = legacy_trade(&message);
    v1["id"] = "st-vdup".into();
    v1["sourceSmsId"] = message.id.into();
    v1["fees"] = 30.into();
    let mut v2 = v1.clone();
    v2["fees"] = 40.into();
    let v_batch = serde_json::json!({"stockTrades": [v1, v2]}).to_string();
    assert_eq!(s.import_legacy_portfolio(&v_batch, message.timestamp_ms).unwrap().imported, 2);
    assert_eq!(s.import_legacy_portfolio(&v_batch, message.timestamp_ms).unwrap().imported, 2);
    let unlocked = s.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades;
    let unlinked_dups: Vec<_> = unlocked.iter()
        .filter(|t| t.id == "st-udup" || t.id.starts_with("st-udup-")).collect();
    assert_eq!(unlinked_dups.len(), 2);
    let vault_dups: Vec<_> = unlocked
        .into_iter().filter(|t| t.id == "st-vdup" || t.id.starts_with("st-vdup-")).collect();
    assert_eq!(vault_dups.len(), 2);
    assert_ne!(vault_dups[0].id, vault_dups[1].id);
    assert_eq!((vault_dups[0].fees, vault_dups[1].fees), (30.0, 40.0));
}

#[test]
fn sms_trade_with_id_encoded_message_id_gets_linked() {
    let mut s = Store::open_in_memory(330).unwrap();
    let m1 = sms(1, 1, BROKER, TRADE);
    let m2 = sms(2, 2, BROKER, TRADE);
    s.ingest_batch(&[m1.clone(), m2.clone()]).unwrap();
    let key = [57; 32];
    s.unlock_vault(&key).unwrap();
    s.set_vaulted(&[1], true, &key).unwrap();

    // Encoded id on vaulted message 1 with differing fees links to message 1 and seals inside vault.
    let mut encoded_vaulted = legacy_trade(&m1);
    encoded_vaulted["id"] = "sms-trd-1-PRIVSTOCK".into();
    encoded_vaulted["fees"] = 15.into();
    assert_eq!(import_legacy_trade(&mut s, encoded_vaulted, m1.timestamp_ms), (1, 0));
    let locked = s.portfolio_data().unwrap().stock_trades;
    assert_eq!(locked.len(), 1);
    assert_eq!(locked[0].id, "sms-trd-2-PRIVSTOCK");

    let unlocked = s.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades;
    let linked: Vec<_> = unlocked.iter().filter(|t| t.source_sms_id == Some(1)).collect();
    assert_eq!(linked.len(), 2);
    assert!(linked.iter().any(|t| t.fees == 15.0));

    // Encoded id on unvaulted message 2 matching every stored field links and replaces cleanly.
    let mut encoded_exact = legacy_trade(&m2);
    encoded_exact["id"] = "sms-trd-2-PRIVSTOCK".into();
    assert_eq!(import_legacy_trade(&mut s, encoded_exact, m2.timestamp_ms), (0, 0));
    assert_eq!(s.portfolio_data().unwrap().stock_trades.len(), 1);
}

#[test]
fn sms_trade_with_no_link_stays_hidden_while_locked() {
    let path = trade_db("unlinked-hidden");
    let key = [57; 32];
    let mut s = Store::open(&path, 330).unwrap();
    s.unlock_vault(&key).unwrap();
    let message = sms(99, 99, BROKER, TRADE);
    let mut unlinked = legacy_trade(&message);
    unlinked["id"] = "sms-trd-99-PRIVSTOCK".into();
    unlinked["note"] = "secret unlinked note".into();
    assert_eq!(import_legacy_trade(&mut s, unlinked.clone(), message.timestamp_ms), (1, 0));
    assert!(s.portfolio_data().unwrap().stock_trades.is_empty());

    // No plaintext details are written to the DB or WAL while locked.
    s.connection().execute_batch("PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
    for file in [&path, &path.with_extension("sqlite-wal")] {
        if let Ok(bytes) = std::fs::read(file) {
            for secret in ["PRIVSTOCK", "secret unlinked note"] {
                assert!(!bytes.windows(secret.len()).any(|w| w == secret.as_bytes()));
            }
        }
    }

    // Wrong key sees nothing; unlocking reveals it as an SMS-source trade.
    assert!(s.portfolio_data_with_vault(Some(&[58; 32])).unwrap().stock_trades.is_empty());
    let revealed = s.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades;
    assert_eq!(revealed.len(), 1);
    assert_eq!(revealed[0].source, sms_types::stocks::TradeSource::Sms);
    assert_eq!(revealed[0].source_sms_id, None);
    assert_eq!(revealed[0].note.as_deref(), Some("secret unlinked note"));

    // Repeating the locked import deduplicates on unlock, while differing details keep both.
    assert_eq!(import_legacy_trade(&mut s, unlinked.clone(), message.timestamp_ms), (1, 0));
    unlinked["fees"] = 33.into();
    assert_eq!(import_legacy_trade(&mut s, unlinked, message.timestamp_ms), (1, 0));
    assert!(s.portfolio_data().unwrap().stock_trades.is_empty());
    let after = s.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades;
    assert_eq!(after.len(), 2);
    assert_ne!(after[0].id, after[1].id);

    // Backup archive preserves encrypted unlinked SMS trades across restore without leaking while locked.
    let archive = s.vault_archive().unwrap();
    assert!(!archive.unlinked_trades.is_empty());
    let mut target = Store::open_in_memory(330).unwrap();
    target.restore_merge_with_vault(&RestoreInput::default(), None, Some(&archive)).unwrap();
    assert!(target.portfolio_data().unwrap().stock_trades.is_empty());
    assert_eq!(target.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades, after);

    // Hiding an unlinked vaulted SMS trade updates the sealed record.
    let hide_id = after[0].id.clone();
    s.update_portfolio_with_vault(
        &sms_types::portfolio_data::PortfolioChange::HideTrade { id: hide_id.clone(), hidden: true },
        message.timestamp_ms,
        Some(&key),
    ).unwrap();
    let hidden_after = s.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades;
    assert!(hidden_after.iter().find(|t| t.id == hide_id).unwrap().hidden);

    drop(s);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn pending_unlinked_trade_reports_pending_and_seals_and_scrubs_when_vault_is_created() {
    let path = trade_db("pending-seal");
    let key = [57; 32];
    let mut s = Store::open(&path, 330).unwrap();
    let message = sms(99, 99, BROKER, TRADE);
    let mut pending = legacy_trade(&message);
    pending["id"] = "sms-trd-99-PRIVSTOCK".into();
    pending["note"] = "pending secret note".into();
    let payload = serde_json::json!({"stockTrades": [pending]}).to_string();

    let first = s.import_legacy_portfolio(&payload, message.timestamp_ms).unwrap();
    assert_eq!((first.imported, first.skipped, first.pending), (0, 0, 1));
    let retry = s.import_legacy_portfolio(&payload, message.timestamp_ms).unwrap();
    assert_eq!((retry.imported, retry.skipped, retry.pending), (0, 0, 0));
    assert!(s.portfolio_data().unwrap().stock_trades.is_empty());
    assert!(s.vault_archive().unwrap().unlinked_trades.is_empty());
    assert_eq!(s.portfolio_backup_data().unwrap().stock_trades.len(), 1);
    assert!(!s.vault_migration_pending().unwrap());

    // Creating the vault (PIN setup calls unlock_vault_with_wrap) seals and scrubs immediately.
    s.unlock_vault_with_wrap(&key, Some("pin-wrap")).unwrap();
    assert!(!s.vault_migration_pending().unwrap());
    let unsealed_count: i64 = s.connection()
        .query_row("SELECT COUNT(*) FROM vault_unlinked_trades WHERE sealed = 0", [], |r| r.get(0))
        .unwrap();
    assert_eq!(unsealed_count, 0);
    assert_eq!(s.vault_archive().unwrap().unlinked_trades.len(), 1);
    assert_eq!(s.portfolio_backup_data().unwrap().stock_trades.len(), 0);
    for file in [&path, &path.with_extension("sqlite-wal")] {
        if let Ok(bytes) = std::fs::read(file) {
            for secret in ["PRIVSTOCK", "pending secret note"] {
                assert!(!bytes.windows(secret.len()).any(|w| w == secret.as_bytes()));
            }
        }
    }
    let revealed = s.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades;
    assert_eq!(revealed.len(), 1);
    assert_eq!(revealed[0].note.as_deref(), Some("pending secret note"));

    // Once a vault key exists (even before unlock after restore), plaintext unlinked storage is refused.
    let archive = s.vault_archive().unwrap();
    let mut restored = Store::open_in_memory(330).unwrap();
    restored.restore_merge_with_vault(&RestoreInput::default(), None, Some(&archive)).unwrap();
    assert!(restored.import_legacy_portfolio(&payload, message.timestamp_ms).is_err());

    drop(s);
    std::fs::remove_file(path).unwrap();
}
