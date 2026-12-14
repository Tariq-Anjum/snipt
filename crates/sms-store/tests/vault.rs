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
    target.unlock_vault(&[1; 32]).unwrap();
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
    let mut target = Store::open_in_memory(330).unwrap();
    target
        .ingest_batch(&[
            sms(1, 1, "VM-OTHER-T", "Local colliding message."),
            sms(2, 2, "VM-FKART-T", "Your order has been delivered."),
            sms(3, 3, "AX-TESTBK-T", "INR 50 credited to A/c XX1024."),
        ])
        .unwrap();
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
    let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("snipt-vault-scrub-{}-{nonce}", std::process::id()));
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
    std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("snipt-{name}-{}-{nonce}.sqlite", std::process::id()))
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
    assert_eq!((report.imported, report.skipped), (1, 0));
    let key = [57; 32];
    s.unlock_vault(&key).unwrap();
    for trades in [
        s.portfolio_data().unwrap().stock_trades,
        s.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades,
    ] {
        assert_eq!(trades.len(), 1);
        assert_eq!((trades[0].id.as_str(), trades[0].source_sms_id), ("st-legacy", None));
        assert_eq!(trades[0].source, sms_types::stocks::TradeSource::Sms);
    }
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
    let archive = s.vault_archive().unwrap();
    let mut record = archive.records[&1].trades.clone().unwrap();
    let pq_public = archive.keys.iter().find(|k| k.public == record.public).unwrap().pq_public.clone();
    let mut aad = b"snipt/vault/record/v1".to_vec();
    aad.extend(record.message_id.to_be_bytes());
    aad.extend(record.thread_id.to_be_bytes());
    aad.extend(b"/trades");
    record.ciphertext = B64.encode(seal(&key, &aad, b"[]").unwrap());
    aad.extend(b"/legacy");
    let mut trade = legacy_trade(&message);
    trade["sourceSmsId"] = message.id.into();
    let batch = serde_json::to_vec(&[trade]).unwrap();
    record.legacy_trade_ciphertext = Some(B64.encode(drop_seal(&record.public, pq_public.as_deref(), &aad, &batch).unwrap()));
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
    let batch = serde_json::json!({"stockTrades": [first, second]}).to_string();
    let report = s.import_legacy_portfolio(&batch, message.timestamp_ms).unwrap();
    assert_eq!((report.imported, report.skipped), (2, 0));
    let retry = s.import_legacy_portfolio(&batch, message.timestamp_ms).unwrap();
    assert_eq!((retry.imported, retry.skipped), (0, 0));
    let manual_dups: Vec<_> = s.portfolio_data().unwrap().stock_trades
        .into_iter().filter(|t| t.id == "trd-dup" || t.id.starts_with("trd-dup~")).collect();
    assert_eq!(manual_dups.len(), 2);
    assert_ne!(manual_dups[0].id, manual_dups[1].id);
    assert_eq!((manual_dups[0].fees, manual_dups[1].fees), (10.0, 20.0));

    let mut u1 = legacy_trade(&message);
    u1["id"] = "st-udup".into();
    u1["fees"] = 11.into();
    let mut u2 = u1.clone();
    u2["fees"] = 22.into();
    let unlinked_batch = serde_json::json!({"stockTrades": [u1, u2]}).to_string();
    let u_report = s.import_legacy_portfolio(&unlinked_batch, message.timestamp_ms).unwrap();
    assert_eq!((u_report.imported, u_report.skipped), (2, 0));
    let u_retry = s.import_legacy_portfolio(&unlinked_batch, message.timestamp_ms).unwrap();
    assert_eq!((u_retry.imported, u_retry.skipped), (0, 0));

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
        .filter(|t| t.id == "st-udup" || t.id.starts_with("st-udup~")).collect();
    assert_eq!(unlinked_dups.len(), 2);
    let vault_dups: Vec<_> = unlocked
        .into_iter().filter(|t| t.id == "st-vdup" || t.id.starts_with("st-vdup~")).collect();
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

fn assert_vault_invariants(s: &Store) {
    let conn = s.connection();
    let i2: i64 = conn.query_row(
        "SELECT COUNT(*) FROM stock_trades t JOIN messages m ON m.id = t.source_sms_id
         JOIN vault_threads v USING(thread_id)",
        [], |r| r.get(0),
    ).unwrap();
    let i3: i64 = conn.query_row(
        "SELECT COUNT(*) FROM messages m JOIN vault_threads v USING(thread_id)
         WHERE m.vault_record IS NULL",
        [], |r| r.get(0),
    ).unwrap();
    assert_eq!((i2, i3), (0, 0), "vault invariants violated: I2={i2}, I3={i3}");
}

struct TestBackup {
    messages: Vec<RawSms>,
    vault_threads: Vec<i64>,
    portfolio: sms_types::portfolio_data::PortfolioData,
    vault: sms_crypto::message_vault::VaultArchive,
}

fn make_backup(s: &Store) -> TestBackup {
    let vault = s.vault_archive().unwrap();
    let vaulted: std::collections::HashSet<i64> = s.vault_thread_ids().unwrap().into_iter().collect();
    let mut messages = s.all_messages().unwrap();
    messages.retain(|m| !vaulted.contains(&m.thread_id) || vault.records.contains_key(&m.id));
    let present: std::collections::HashSet<i64> = messages.iter().map(|m| m.thread_id).collect();
    let mut vault_threads = s.vault_thread_ids().unwrap();
    vault_threads.retain(|id| present.contains(id));
    TestBackup {
        messages,
        vault_threads,
        portfolio: s.portfolio_data().unwrap(),
        vault,
    }
}

fn restore_backup_with_key(
    target: &mut Store,
    b: &TestBackup,
    key: Option<&[u8; 32]>,
) -> sms_store::Result<sms_store::RestoreOutcome> {
    target.restore_merge_with_key(
        &RestoreInput {
            messages: &b.messages,
            vault_thread_ids: &b.vault_threads,
            ..Default::default()
        },
        Some(&b.portfolio),
        (!b.vault.records.is_empty() || !b.vault.keys.is_empty()).then_some(&b.vault),
        key,
    )
}

fn restore_backup(target: &mut Store, b: &TestBackup) -> sms_store::RestoreOutcome {
    restore_backup_with_key(target, b, None).unwrap()
}

fn trade_identities(trades: &[sms_types::stocks::StockTrade]) -> Vec<String> {
    let mut list: Vec<String> = trades.iter().map(|t| {
        let mut c = t.clone();
        c.id.clear();
        c.symbol = c.symbol.to_ascii_uppercase();
        serde_json::to_string(&c).unwrap()
    }).collect();
    list.sort();
    list
}

#[test]
fn t1_unlinked_sms_trade_is_plain_and_survives_vault_and_restore() {
    let mut s = Store::open_in_memory(330).unwrap();
    let message = sms(99, 99, BROKER, TRADE);
    let mut unlinked = legacy_trade(&message);
    unlinked["id"] = "sms-trd-99-PRIVSTOCK".into();
    unlinked["note"] = "unlinked visible note".into();
    assert_eq!(import_legacy_trade(&mut s, unlinked, message.timestamp_ms), (1, 0));
    assert_vault_invariants(&s);
    assert!(!s.vault_migration_pending().unwrap());

    let plain = s.portfolio_data().unwrap().stock_trades;
    assert_eq!(plain.len(), 1);
    assert_eq!((plain[0].id.as_str(), plain[0].source_sms_id), ("st-trd-99-PRIVSTOCK", None));

    let key = [57; 32];
    s.unlock_vault(&key).unwrap();
    s.ingest_batch(&[sms(1, 1, BROKER, TRADE)]).unwrap();
    s.set_vaulted(&[1], true, &key).unwrap();
    assert_vault_invariants(&s);
    assert_eq!(s.portfolio_data().unwrap().stock_trades, plain);
    assert!(s.vault_archive().unwrap().unlinked_trades.is_empty());

    let backup = make_backup(&s);
    let mut target = Store::open_in_memory(330).unwrap();
    restore_backup(&mut target, &backup);
    assert_vault_invariants(&target);
    assert_eq!(target.portfolio_data().unwrap().stock_trades, plain);
}

#[test]
fn t2_mixed_restore_into_store_with_unlinked_rows_seals_vault_trades_and_keeps_plain_ones() {
    let key = [57; 32];
    let mut src = Store::open_in_memory(330).unwrap();
    let m1 = sms(1, 1, BROKER, TRADE);
    src.ingest_batch(std::slice::from_ref(&m1)).unwrap();
    src.unlock_vault(&key).unwrap();
    src.set_vaulted(&[1], true, &key).unwrap();
    let mut vt = legacy_trade(&m1);
    vt["id"] = "st-vault-secret".into();
    vt["sourceSmsId"] = m1.id.into();
    vt["note"] = "vault-secret-note-t2".into();
    assert_eq!(import_legacy_trade(&mut src, vt, m1.timestamp_ms), (1, 0));
    let mut pm = legacy_trade(&m1);
    pm["id"] = "trd-src-manual".into();
    pm["source"] = "manual".into();
    assert_eq!(import_legacy_trade(&mut src, pm, m1.timestamp_ms), (1, 0));
    let backup = make_backup(&src);

    let path = trade_db("t2-mixed");
    let mut target = Store::open(&path, 330).unwrap();
    let mut u = legacy_trade(&m1);
    u["id"] = "st-target-unlinked".into();
    assert_eq!(import_legacy_trade(&mut target, u, m1.timestamp_ms), (1, 0));
    let mut ord = legacy_trade(&m1);
    ord["id"] = "trd-target-ord".into();
    ord["source"] = "manual".into();
    assert_eq!(import_legacy_trade(&mut target, ord, m1.timestamp_ms), (1, 0));

    restore_backup(&mut target, &backup);
    assert_vault_invariants(&target);
    target.connection().execute_batch("PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
    for file in [&path, &path.with_extension("sqlite-wal")] {
        let bytes = std::fs::read(file).unwrap();
        assert!(!bytes.windows(b"vault-secret-note-t2".len()).any(|w| w == b"vault-secret-note-t2"));
    }
    assert_eq!(target.portfolio_data().unwrap().stock_trades.len(), 3);
    assert_eq!(target.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades.len(), 5);
    drop(target);
    std::fs::remove_file(path).unwrap();
}

fn mixed_source(key: &[u8; 32]) -> Store {
    let mut s = Store::open_in_memory(330).unwrap();
    let m_plain = sms(1, 1, BROKER, TRADE);
    let m_vault = sms(2, 2, BROKER, &TRADE.replace("PRIVSTOCK", "VAULTSTK"));
    s.ingest_batch(&[m_plain.clone(), m_vault.clone()]).unwrap();
    s.unlock_vault(key).unwrap();
    s.set_vaulted(&[2], true, key).unwrap();

    let mut manual = legacy_trade(&m_plain);
    manual["id"] = "trd-manual".into();
    manual["source"] = "manual".into();
    let mut unlinked = legacy_trade(&m_plain);
    unlinked["id"] = "st-unlinked".into();
    let mut linked_plain = legacy_trade(&m_plain);
    linked_plain["id"] = "st-linked-plain".into();
    linked_plain["sourceSmsId"] = m_plain.id.into();
    linked_plain["fees"] = 7.into();
    let mut linked_vault = legacy_trade(&m_vault);
    linked_vault["id"] = "st-linked-vault".into();
    linked_vault["symbol"] = "VAULTSTK".into();
    linked_vault["sourceSmsId"] = m_vault.id.into();
    linked_vault["fees"] = 9.into();
    let payload = serde_json::json!({"stockTrades": [manual, unlinked, linked_plain, linked_vault]}).to_string();
    s.import_legacy_portfolio(&payload, m_plain.timestamp_ms).unwrap();
    assert_vault_invariants(&s);
    s
}

#[test]
fn t3_t4_fresh_install_mixed_backup_and_idempotent_restore() {
    let key = [61; 32];
    let mut src = mixed_source(&key);
    let backup = make_backup(&src);
    let expected_locked = src.portfolio_data().unwrap().stock_trades;
    let expected_unlocked = trade_identities(&src.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades);

    let mut target = Store::open_in_memory(330).unwrap();
    restore_backup(&mut target, &backup);
    assert_vault_invariants(&target);
    assert_eq!(target.portfolio_data().unwrap().stock_trades, expected_locked);
    target.unlock_vault(&key).unwrap();
    assert_eq!(
        trade_identities(&target.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades),
        expected_unlocked,
    );

    // T4: restore twice into target and once back into source.
    restore_backup(&mut target, &backup);
    assert_vault_invariants(&target);
    assert_eq!(target.portfolio_data().unwrap().stock_trades, expected_locked);
    assert_eq!(
        trade_identities(&target.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades),
        expected_unlocked,
    );
    restore_backup(&mut src, &backup);
    assert_vault_invariants(&src);
    assert_eq!(
        trade_identities(&src.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades),
        expected_unlocked,
    );
}

#[test]
fn t5_restore_into_a_store_with_its_own_locked_vault() {
    let key_src = [62; 32];
    let key_tgt = [63; 32];
    let mut src = Store::open_in_memory(330).unwrap();
    let m_src = sms(10, 10, BROKER, &TRADE.replace("PRIVSTOCK", "SRCSTK"));
    src.ingest_batch(std::slice::from_ref(&m_src)).unwrap();
    src.unlock_vault(&key_src).unwrap();
    src.set_vaulted(&[10], true, &key_src).unwrap();
    let mut pm = legacy_trade(&m_src);
    pm["id"] = "trd-t5-src".into();
    pm["source"] = "manual".into();
    pm["symbol"] = "SRCPLAIN".into();
    assert_eq!(import_legacy_trade(&mut src, pm, m_src.timestamp_ms), (1, 0));
    let backup = make_backup(&src);

    let mut target = mixed_source(&key_tgt);
    restore_backup(&mut target, &backup);
    assert_vault_invariants(&target);
    assert_eq!(target.portfolio_data().unwrap().stock_trades.len(), 5);
    let with_tgt = target.portfolio_data_with_vault(Some(&key_tgt)).unwrap().stock_trades;
    assert_eq!(with_tgt.len(), 7);
    assert!(with_tgt.iter().any(|t| t.symbol == "VAULTSTK"));
    let with_src = target.portfolio_data_with_vault(Some(&key_src)).unwrap().stock_trades;
    assert_eq!(with_src.len(), 6);
    assert!(with_src.iter().any(|t| t.symbol == "SRCSTK"));
}

fn t6_pair(base: &serde_json::Value, id_a: &str, id_b: &str, f1: i64, f2: i64) -> [serde_json::Value; 3] {
    let mut a = base.clone();
    a["id"] = id_a.into();
    a["fees"] = f1.into();
    let mut b = a.clone();
    b["id"] = id_b.into();
    b["fees"] = f2.into();
    let mut c = b.clone();
    c["id"] = id_a.into();
    [a, b, c]
}

#[test]
fn t6_identical_trade_under_an_unrelated_id_is_kept() {
    let mut s = Store::open_in_memory(330).unwrap();
    let m1 = sms(1, 1, BROKER, "No trade parsed here");
    s.ingest_batch(std::slice::from_ref(&m1)).unwrap();

    let mut base = legacy_trade(&m1);
    base["source"] = "manual".into();
    let [a, b, c] = t6_pair(&base, "x", "y", 10, 20);
    for (t, exp) in [(a, (1, 0)), (b, (1, 0)), (c.clone(), (1, 0)), (c.clone(), (0, 0))] {
        assert_eq!(import_legacy_trade(&mut s, t, m1.timestamp_ms), exp);
    }
    let plain = s.portfolio_data().unwrap().stock_trades;
    assert_eq!(plain.len(), 3);
    assert!(plain.iter().any(|t| t.id.starts_with("x~") && t.fees == 20.0));

    let key = [64; 32];
    s.unlock_vault(&key).unwrap();
    s.set_vaulted(&[1], true, &key).unwrap();
    let mut vbase = legacy_trade(&m1);
    vbase["sourceSmsId"] = m1.id.into();
    let [va, vb, vc] = t6_pair(&vbase, "vx", "vy", 11, 21);
    for t in [va, vb, vc.clone(), vc] {
        assert_eq!(import_legacy_trade(&mut s, t, m1.timestamp_ms), (1, 0));
    }
    assert_vault_invariants(&s);
    let unlocked = s.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades;
    assert_eq!(unlocked.iter().filter(|t| t.source_sms_id == Some(1)).count(), 3);
    assert!(unlocked.iter().any(|t| t.id.starts_with("vx~") && t.fees == 21.0));

    let mut target = Store::open_in_memory(330).unwrap();
    let p_ab: sms_types::portfolio_data::PortfolioData = serde_json::from_value(serde_json::json!({
        "stockTrades": [plain[0].clone(), plain[1].clone()]
    })).unwrap();
    let p_c: sms_types::portfolio_data::PortfolioData = serde_json::from_value(serde_json::json!({
        "stockTrades": [serde_json::from_value::<sms_types::stocks::StockTrade>(c).unwrap()]
    })).unwrap();
    target.restore_merge_with_portfolio(&RestoreInput::default(), Some(&p_ab)).unwrap();
    target.restore_merge_with_portfolio(&RestoreInput::default(), Some(&p_c)).unwrap();
    target.restore_merge_with_portfolio(&RestoreInput::default(), Some(&p_c)).unwrap();
    assert_vault_invariants(&target);
    assert_eq!(target.portfolio_data().unwrap().stock_trades.len(), 3);
}

fn t7_legacy_blob(m_plain: &RawSms, m_vault: &RawSms) -> String {
    let mut replaced = legacy_trade(m_plain);
    replaced["sourceSmsId"] = m_plain.id.into();
    let mut manual = legacy_trade(m_plain);
    manual["id"] = "trd-m".into();
    manual["source"] = "manual".into();
    let mut colliding = manual.clone();
    colliding["fees"] = 45.into();
    let mut unlinked = legacy_trade(m_plain);
    unlinked["id"] = "st-unlinked".into();
    let mut linked_plain = legacy_trade(m_plain);
    linked_plain["id"] = "st-lp".into();
    linked_plain["sourceSmsId"] = m_plain.id.into();
    linked_plain["fees"] = 12.into();
    let mut linked_vault = legacy_trade(m_vault);
    linked_vault["id"] = "st-lv".into();
    linked_vault["sourceSmsId"] = m_vault.id.into();
    linked_vault["fees"] = 14.into();
    serde_json::json!({
        "stockTrades": [manual, colliding, unlinked, linked_plain, linked_vault, replaced]
    }).to_string()
}

#[test]
fn t7_repeat_legacy_import_is_idempotent() {
    let m_plain = sms(1, 1, BROKER, TRADE);
    let m_vault = sms(2, 2, BROKER, TRADE);
    let blob = t7_legacy_blob(&m_plain, &m_vault);
    let key = [65; 32];

    let mut a = Store::open_in_memory(330).unwrap();
    a.ingest_batch(&[m_plain.clone(), m_vault.clone()]).unwrap();
    assert_eq!(a.import_legacy_portfolio(&blob, m_plain.timestamp_ms).unwrap().imported, 5);
    let a_before = a.portfolio_data().unwrap().stock_trades;
    assert_eq!(a.import_legacy_portfolio(&blob, m_plain.timestamp_ms).unwrap().imported, 0);
    assert_eq!(a.portfolio_data().unwrap().stock_trades, a_before);
    assert_vault_invariants(&a);

    let mut b = Store::open_in_memory(330).unwrap();
    b.ingest_batch(&[m_plain.clone(), m_vault.clone()]).unwrap();
    b.unlock_vault(&key).unwrap();
    b.set_vaulted(&[2], true, &key).unwrap();
    b.import_legacy_portfolio(&blob, m_plain.timestamp_ms).unwrap();
    let plain_before = b.portfolio_data().unwrap().stock_trades;
    let b_unlocked = trade_identities(&b.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades);
    b.import_legacy_portfolio(&blob, m_plain.timestamp_ms).unwrap();
    assert_eq!(b.portfolio_data().unwrap().stock_trades, plain_before);
    assert_eq!(trade_identities(&b.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades), b_unlocked);
    assert_vault_invariants(&b);

    let mut holder = Store::open_in_memory(330).unwrap();
    holder.ingest_batch(&[m_vault]).unwrap();
    holder.unlock_vault(&key).unwrap();
    holder.set_vaulted(&[2], true, &key).unwrap();
    let backup = make_backup(&holder);
    let mut c = Store::open_in_memory(330).unwrap();
    c.ingest_batch(&[m_plain]).unwrap();
    restore_backup(&mut c, &backup);
    c.import_legacy_portfolio(&blob, 1_795_336_200_001).unwrap();
    let c_plain_before = c.portfolio_data().unwrap().stock_trades;
    let c_unlocked_before = trade_identities(&c.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades);
    c.import_legacy_portfolio(&blob, 1_795_336_200_001).unwrap();
    assert_eq!(c.portfolio_data().unwrap().stock_trades, c_plain_before);
    assert_eq!(trade_identities(&c.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades), c_unlocked_before);
    assert_vault_invariants(&c);
    c.unlock_vault(&key).unwrap();
    assert_eq!(trade_identities(&c.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades), b_unlocked);
}

#[test]
fn t8_plain_restore_into_vault_thread_without_active_key_is_refused() {
    let key = [66; 32];
    let mut src = Store::open_in_memory(330).unwrap();
    src.ingest_batch(&[sms(1, 1, BROKER, "existing vaulted")]).unwrap();
    src.unlock_vault(&key).unwrap();
    src.set_vaulted(&[1], true, &key).unwrap();
    let backup = make_backup(&src);

    let mut target = Store::open_in_memory(330).unwrap();
    restore_backup(&mut target, &backup);
    let before_msgs = target.message_count().unwrap();
    let before_trades = target.portfolio_data().unwrap().stock_trades.len();

    let incoming = [sms(2, 1, BROKER, TRADE)];
    let err = target.restore_merge(&RestoreInput { messages: &incoming, ..Default::default() });
    assert!(err.is_err());
    assert_eq!(target.message_count().unwrap(), before_msgs);
    assert_eq!(target.portfolio_data().unwrap().stock_trades.len(), before_trades);
    assert_vault_invariants(&target);
}

#[test]
fn t9_unmapped_linked_trade_is_kept_detached_and_rebuilt_one_is_counted() {
    let mut target = Store::open_in_memory(330).unwrap();
    let portfolio: sms_types::portfolio_data::PortfolioData = serde_json::from_value(serde_json::json!({
        "stockTrades": [
            {"id": "st-legacy-detached", "symbol": "INFY", "exchange": "NSE", "side": "BUY",
             "quantity": 2, "price": 1500, "fees": 0, "timestampMs": 1795336200001_i64,
             "source": "sms", "sourceSmsId": 999},
            {"id": "sms-trd-999-INFY", "symbol": "INFY", "exchange": "NSE", "side": "BUY",
             "quantity": 3, "price": 1500, "fees": 0, "timestampMs": 1795336200002_i64,
             "source": "sms", "sourceSmsId": 999}
        ]
    })).unwrap();
    let outcome = target.restore_merge_with_portfolio(&RestoreInput::default(), Some(&portfolio)).unwrap();
    assert_eq!(outcome.skipped_portfolio, 1);
    assert_vault_invariants(&target);
    let trades = target.portfolio_data().unwrap().stock_trades;
    assert_eq!(trades.len(), 1);
    assert_eq!((trades[0].id.as_str(), trades[0].source_sms_id), ("st-legacy-detached", None));
    assert_eq!(trades[0].source, sms_types::stocks::TradeSource::Sms);
}

#[test]
fn t10_v18_unlinked_rows_migrate_to_plain_trades() {
    let path = trade_db("v18-mig");
    let s = Store::open(&path, 330).unwrap();
    let trade_json = serde_json::json!({
        "id": "st-mig-plain", "symbol": "INFY", "exchange": "NSE", "side": "BUY",
        "quantity": 4, "price": 1500, "fees": 0, "timestampMs": 1_795_336_200_001_i64,
        "source": "sms", "sourceSmsId": 99
    }).to_string();
    s.connection().execute(
        "INSERT INTO stock_trades(id, symbol, exchange, side, quantity, price_per_share,
                                  charges, timestamp_ms, source)
         VALUES ('trd-t10-manual', 'TCS', 'NSE', 'BUY', 2, 3000, 0, 1795336200000, 'manual')",
        [],
    ).unwrap();
    let manual_before = s.portfolio_data().unwrap().stock_trades;
    s.connection().execute_batch(
        "CREATE TABLE vault_unlinked_trades (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            sealed INTEGER NOT NULL CHECK (sealed IN (0, 1)),
            payload TEXT NOT NULL
        );"
    ).unwrap();
    s.connection().execute(
        "INSERT INTO vault_unlinked_trades(sealed, payload) VALUES (0, ?1), (1, '{\"sealed\":true}')",
        [trade_json],
    ).unwrap();
    s.connection().execute_batch("PRAGMA user_version = 18;").unwrap();
    drop(s);

    let s = Store::open(&path, 330).unwrap();
    let version: i64 = s.connection().pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
    assert_eq!(version, sms_store::migrate::LATEST_VERSION);
    let table_exists: bool = s.connection().prepare(
        "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'vault_unlinked_trades'",
    ).unwrap().exists([]).unwrap();
    assert!(!table_exists);
    let trades = s.portfolio_data().unwrap().stock_trades;
    assert_eq!(trades.len(), 2);
    assert_eq!(trades[0], manual_before[0]);
    assert_eq!((trades[1].id.as_str(), trades[1].source_sms_id), ("st-mig-plain", None));
    assert_vault_invariants(&s);
    drop(s);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn t11_archive_with_prerelease_unlinked_trades_is_refused() {
    let mut s = Store::open_in_memory(330).unwrap();
    let key = [67; 32];
    let drop_key = sms_crypto::message_vault::DropKey::new(&key).unwrap();
    let archive: sms_crypto::message_vault::VaultArchive = serde_json::from_value(serde_json::json!({
        "keys": [drop_key],
        "records": {},
        "unlinkedTrades": [{
            "public": drop_key.public,
            "messageId": 0,
            "threadId": 0,
            "dropBox": true,
            "ciphertext": "A".repeat(88)
        }]
    })).unwrap();
    let messages = [sms(1, 1, BROKER, "hello")];
    let err = s.restore_merge_with_vault(
        &RestoreInput { messages: &messages, ..Default::default() },
        None,
        Some(&archive),
    );
    assert!(err.is_err());
    assert_eq!(s.message_count().unwrap(), 0);
    assert!(s.vault_archive().unwrap().keys.is_empty());
}

#[test]
fn t12_manual_trade_never_gains_hidden_on_restore() {
    let mut s = Store::open_in_memory(330).unwrap();
    let portfolio: sms_types::portfolio_data::PortfolioData = serde_json::from_value(serde_json::json!({
        "stockTrades": [
            {"id": "trd-man", "symbol": "INFY", "exchange": "NSE", "side": "BUY",
             "quantity": 1, "price": 1500, "fees": 0, "timestampMs": 1795336200001_i64,
             "source": "manual", "hidden": false}
        ]
    })).unwrap();
    s.restore_merge_with_portfolio(&RestoreInput::default(), Some(&portfolio)).unwrap();
    let hidden_copy: sms_types::portfolio_data::PortfolioData = serde_json::from_value(serde_json::json!({
        "stockTrades": [
            {"id": "trd-man", "symbol": "INFY", "exchange": "NSE", "side": "BUY",
             "quantity": 1, "price": 1500, "fees": 0, "timestampMs": 1795336200001_i64,
             "source": "manual", "hidden": true}
        ]
    })).unwrap();
    s.restore_merge_with_portfolio(&RestoreInput::default(), Some(&hidden_copy)).unwrap();
    assert!(!s.portfolio_data().unwrap().stock_trades[0].hidden);
}

fn vault_trades_col(s: &Store) -> Vec<Option<String>> {
    let mut stmt = s.connection().prepare("SELECT vault_trades FROM messages ORDER BY id").unwrap();
    stmt.query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect()
}

fn n1_setup(key: &[u8; 32]) -> (Store, RawSms, TestBackup) {
    let mut src = Store::open_in_memory(330).unwrap();
    let m = sms(1, 1, BROKER, TRADE);
    src.ingest_batch(std::slice::from_ref(&m)).unwrap();
    src.unlock_vault(key).unwrap();
    src.set_vaulted(&[1], true, key).unwrap();
    let b1 = make_backup(&src);
    (src, m, b1)
}

fn n1_add_t2(src: &mut Store, m: &RawSms) {
    let mut t2 = legacy_trade(m);
    t2["id"] = "st-n1-t2".into();
    t2["sourceSmsId"] = m.id.into();
    t2["fees"] = 15.into();
    assert_eq!(import_legacy_trade(src, t2, m.timestamp_ms), (1, 0));
}

#[test]
fn plain_restore_that_vaults_a_thread_without_any_key_is_refused_at_seal() {
    let mut target = Store::open_in_memory(330).unwrap();
    let incoming = [sms(1, 7, BROKER, TRADE)];
    let err = target.restore_merge(&RestoreInput {
        messages: &incoming,
        vault_thread_ids: &[7],
        ..Default::default()
    }).unwrap_err();
    assert_eq!(
        err.to_string(),
        "invalid input: Unlock the vault before merging encrypted and existing messages"
    );
    assert_eq!(target.message_count().unwrap(), 0);
    let vt: i64 = target.connection()
        .query_row("SELECT COUNT(*) FROM vault_threads", [], |r| r.get(0)).unwrap();
    assert_eq!(vt, 0);
    assert!(target.portfolio_data().unwrap().stock_trades.is_empty());
    assert_vault_invariants(&target);
}

#[test]
fn newer_backup_merges_trades_into_existing_sealed_message_while_locked() {
    let key = [71; 32];
    let (mut src, m, b1) = n1_setup(&key);
    let mut target = Store::open_in_memory(330).unwrap();
    restore_backup_with_key(&mut target, &b1, None).unwrap();

    n1_add_t2(&mut src, &m);
    let b2 = make_backup(&src);
    let expected = trade_identities(&src.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades);
    assert_eq!(expected.len(), 2);

    restore_backup_with_key(&mut target, &b2, None).unwrap();
    assert_eq!(target.message_count().unwrap(), 1);
    assert_eq!(trade_identities(&target.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades), expected);

    let vt_before = vault_trades_col(&target);
    restore_backup_with_key(&mut target, &b2, None).unwrap();
    assert_eq!(vault_trades_col(&target), vt_before);
    assert_eq!(trade_identities(&target.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades), expected);

    restore_backup_with_key(&mut target, &b1, None).unwrap();
    assert_eq!(trade_identities(&target.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades), expected);
    assert_vault_invariants(&target);
}

#[test]
fn newer_resealed_backup_content_matches_with_key() {
    let key = [72; 32];
    let (mut src, m, b1) = n1_setup(&key);
    let mut target = Store::open_in_memory(330).unwrap();
    restore_backup_with_key(&mut target, &b1, None).unwrap();

    n1_add_t2(&mut src, &m);
    src.set_vaulted(&[1], false, &key).unwrap();
    src.set_vaulted(&[1], true, &key).unwrap();
    let b2 = make_backup(&src);
    let expected = trade_identities(&src.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades);

    let vt_before = vault_trades_col(&target);
    let err = restore_backup_with_key(&mut target, &b2, None).unwrap_err();
    assert!(err.to_string().contains("Unlock the vault"));
    assert_eq!(target.message_count().unwrap(), 1);
    assert_eq!(vault_trades_col(&target), vt_before);

    restore_backup_with_key(&mut target, &b2, Some(&key)).unwrap();
    assert_eq!(target.message_count().unwrap(), 1);
    assert_eq!(trade_identities(&target.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades), expected);

    restore_backup_with_key(&mut target, &b2, Some(&key)).unwrap();
    assert_eq!(target.message_count().unwrap(), 1);
    assert_eq!(trade_identities(&target.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades), expected);
    assert_vault_invariants(&target);
}

fn n2_setup(key: &[u8; 32]) -> (Store, TestBackup) {
    let mut target = Store::open_in_memory(330).unwrap();
    target.ingest_batch(&[sms(99, 99, BROKER, "prior vaulted msg")]).unwrap();
    target.unlock_vault(key).unwrap();
    target.set_vaulted(&[99], true, key).unwrap();

    let mut src = Store::open_in_memory(330).unwrap();
    src.ingest_batch(&[sms(1, 1, BROKER, TRADE)]).unwrap();
    (target, make_backup(&src))
}

#[test]
fn same_ordinary_backup_twice_into_locked_vault_never_duplicates() {
    let key = [73; 32];
    let (mut target, ordinary) = n2_setup(&key);

    restore_backup_with_key(&mut target, &ordinary, None).unwrap();
    assert_eq!(target.message_count().unwrap(), 2);
    assert!(target.portfolio_data().unwrap().stock_trades.is_empty());
    let expected = trade_identities(&target.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades);
    assert_eq!(expected.len(), 1);

    let vt_before = vault_trades_col(&target);
    let err = restore_backup_with_key(&mut target, &ordinary, None).unwrap_err();
    assert!(err.to_string().contains("Unlock the vault"));
    assert_eq!(target.message_count().unwrap(), 2);
    assert_eq!(vault_trades_col(&target), vt_before);
    assert_eq!(trade_identities(&target.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades), expected);

    let out = restore_backup_with_key(&mut target, &ordinary, Some(&key)).unwrap();
    assert_eq!((out.ingest.skipped_existing, out.ingest.inserted), (1, 0));
    assert_eq!(target.message_count().unwrap(), 2);
    assert_eq!(trade_identities(&target.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades), expected);
    assert_vault_invariants(&target);
}

#[test]
fn same_metadata_different_body_is_kept_with_key() {
    let key = [74; 32];
    let (mut target, ordinary) = n2_setup(&key);
    restore_backup_with_key(&mut target, &ordinary, None).unwrap();

    let mut src2 = Store::open_in_memory(330).unwrap();
    src2.ingest_batch(&[sms(1, 1, BROKER, &TRADE.replace("BOUGHT 5", "BOUGHT 6"))]).unwrap();
    let other = make_backup(&src2);

    let out = restore_backup_with_key(&mut target, &other, Some(&key)).unwrap();
    assert_eq!(out.ingest.inserted, 1);
    assert_eq!(target.message_count().unwrap(), 3);
    let opened = target.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades;
    assert_eq!(opened.len(), 2);
    assert!(opened.iter().any(|t| t.quantity == 5.0) && opened.iter().any(|t| t.quantity == 6.0));
    assert_vault_invariants(&target);
}

fn n3_pair(id1: &str, id2: &str, fees: i64, source: &str, sms_id: Option<i64>) -> serde_json::Value {
    let mut t1 = serde_json::json!({
        "id": id1, "symbol": "PRIVSTOCK", "companyName": "PRIVSTOCK", "exchange": "NSE",
        "side": "BUY", "quantity": 5, "price": 1500, "fees": fees, "timestampMs": 1_795_336_200_001_i64,
        "broker": "Zerodha", "source": source, "sourceBody": TRADE
    });
    if let Some(id) = sms_id { t1["sourceSmsId"] = id.into(); }
    let mut t2 = t1.clone();
    t2["id"] = id2.into();
    serde_json::json!({"stockTrades": [t1, t2]})
}

#[test]
fn long_ids_sharing_a_prefix_never_merge() {
    let base = "x".repeat(250);
    let (id1, id2) = (format!("{base}aaaaa1"), format!("{base}aaaaa2"));
    let d0 = n3_pair(&id1, &id2, 10, "manual", None);
    let d1 = n3_pair(&id1, &id2, 20, "manual", None);

    let mut s = Store::open_in_memory(330).unwrap();
    assert_eq!(s.import_legacy_portfolio(&d0.to_string(), 1_795_336_200_001).unwrap().imported, 2);
    assert_eq!(s.import_legacy_portfolio(&d1.to_string(), 1_795_336_200_001).unwrap().imported, 2);
    assert_eq!(s.import_legacy_portfolio(&d1.to_string(), 1_795_336_200_001).unwrap().imported, 0);
    let plain = s.portfolio_data().unwrap().stock_trades;
    assert_eq!(plain.len(), 4);
    let derived: Vec<_> = plain.iter().filter(|t| t.id.contains('~')).collect();
    assert_eq!(derived.len(), 2);
    assert_ne!(derived[0].id, derived[1].id);
    assert!(derived.iter().all(|t| t.id.len() <= 256));

    let p0: sms_types::portfolio_data::PortfolioData = serde_json::from_value(d0).unwrap();
    let p1: sms_types::portfolio_data::PortfolioData = serde_json::from_value(d1).unwrap();
    let mut r = Store::open_in_memory(330).unwrap();
    r.restore_merge_with_portfolio(&RestoreInput::default(), Some(&p0)).unwrap();
    r.restore_merge_with_portfolio(&RestoreInput::default(), Some(&p1)).unwrap();
    r.restore_merge_with_portfolio(&RestoreInput::default(), Some(&p1)).unwrap();
    assert_eq!(r.portfolio_data().unwrap().stock_trades.len(), 4);

    let key = [75; 32];
    let mut v = Store::open_in_memory(330).unwrap();
    v.ingest_batch(&[sms(1, 1, BROKER, "No trade parsed here")]).unwrap();
    v.unlock_vault(&key).unwrap();
    v.set_vaulted(&[1], true, &key).unwrap();
    let vd0 = n3_pair(&id1, &id2, 10, "sms", Some(1)).to_string();
    let vd1 = n3_pair(&id1, &id2, 20, "sms", Some(1)).to_string();
    v.import_legacy_portfolio(&vd0, 1_795_336_200_001).unwrap();
    v.import_legacy_portfolio(&vd1, 1_795_336_200_001).unwrap();
    assert_eq!(v.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades.len(), 4);

    let c0 = n3_pair("sms-q-1", "st-q-1", 10, "manual", None).to_string();
    let c1 = n3_pair("sms-q-1", "st-q-1", 20, "manual", None).to_string();
    v.import_legacy_portfolio(&c0, 1_795_336_200_001).unwrap();
    v.import_legacy_portfolio(&c1, 1_795_336_200_001).unwrap();
    assert_eq!(v.portfolio_data().unwrap().stock_trades.len(), 4);
    assert_vault_invariants(&v);
}

#[test]
fn foreign_generation_record_is_kept_not_dropped() {
    let (key_a, key_b) = ([76; 32], [77; 32]);
    let m = sms(1, 1, BROKER, TRADE);
    let mut src = Store::open_in_memory(330).unwrap();
    src.ingest_batch(std::slice::from_ref(&m)).unwrap();
    src.unlock_vault(&key_a).unwrap();
    src.set_vaulted(&[1], true, &key_a).unwrap();
    let archive = make_backup(&src);

    let mut target = Store::open_in_memory(330).unwrap();
    target.ingest_batch(&[m]).unwrap();
    target.unlock_vault(&key_b).unwrap();

    let out = restore_backup_with_key(&mut target, &archive, Some(&key_b)).unwrap();
    assert_eq!(out.ingest.inserted, 1);
    assert_eq!(target.message_count().unwrap(), 2);

    let out2 = restore_backup_with_key(&mut target, &archive, Some(&key_b)).unwrap();
    assert_eq!((out2.ingest.skipped_existing, out2.ingest.inserted), (1, 0));
    assert_eq!(target.message_count().unwrap(), 2);
    assert_vault_invariants(&target);
}

fn insert_test_part(s: &Store, msg_id: i64) {
    s.connection()
        .execute(
            "INSERT INTO mms_parts(msg_id, seq, kind, content_type, size, data, thumb, display_ok)
             VALUES (?1, 0, 'image', 'image/png', 3, x'010203', x'040506', 1)",
            [msg_id],
        )
        .unwrap();
}

#[test]
fn matched_exact_message_gets_missing_attachment_while_locked() {
    let key = [81; 32];
    let mut source = store();
    insert_test_part(&source, 1);
    source.unlock_vault(&key).unwrap();
    source.set_vaulted(&[1], true, &key).unwrap();
    let backup = make_backup(&source);

    let mut target = Store::open_in_memory(330).unwrap();
    restore_backup_with_key(&mut target, &backup, None).unwrap();
    target.connection().execute("DELETE FROM mms_parts", []).unwrap();
    let count_before = target.message_count().unwrap();

    let out = restore_backup_with_key(&mut target, &backup, None).unwrap();
    assert_eq!(out.ingest.inserted, 0);
    assert_eq!(target.message_count().unwrap(), count_before);

    let rows: Vec<(i64, bool)> = target
        .connection()
        .prepare(
            "SELECT part_id, vault_record IS NOT NULL AND name IS NULL AND data IS NULL AND thumb IS NULL
             FROM mms_parts WHERE msg_id = 1",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].1);
    let part = rows[0].0;
    assert_eq!(target.mms_image_with_vault(part, false, Some(&key)).unwrap().unwrap().1, [1, 2, 3]);
    assert_eq!(target.mms_image_with_vault(part, true, Some(&key)).unwrap().unwrap().1, [4, 5, 6]);

    restore_backup_with_key(&mut target, &backup, None).unwrap();
    let n: i64 = target.connection().query_row("SELECT COUNT(*) FROM mms_parts", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 1);
    assert_vault_invariants(&target);
}

#[test]
fn content_matched_sealed_message_gets_missing_attachment_with_key() {
    let key = [82; 32];
    let mut source = Store::open_in_memory(330).unwrap();
    source
        .ingest_batch(&[sms(1, 1, "AX-TESTBK-T", "Your sign-in OTP is 456210.")])
        .unwrap();
    insert_test_part(&source, 1);
    source.unlock_vault(&key).unwrap();
    source.set_vaulted(&[1], true, &key).unwrap();
    let backup = make_backup(&source);

    let mut target = Store::open_in_memory(330).unwrap();
    target
        .ingest_batch(&[sms(1, 1, "AX-TESTBK-T", "Your sign-in OTP is 456210.")])
        .unwrap();
    target.unlock_vault(&key).unwrap();
    target.set_vaulted(&[1], true, &key).unwrap();

    let err = restore_backup_with_key(&mut target, &backup, None).unwrap_err();
    assert!(err.to_string().contains(sms_store::UNLOCK_TO_MERGE));
    let n0: i64 = target.connection().query_row("SELECT COUNT(*) FROM mms_parts", [], |r| r.get(0)).unwrap();
    assert_eq!(n0, 0);

    let out = restore_backup_with_key(&mut target, &backup, Some(&key)).unwrap();
    assert_eq!(out.ingest.inserted, 0);
    let (part, sealed_clean): (i64, bool) = target
        .connection()
        .query_row(
            "SELECT part_id, vault_record IS NOT NULL AND name IS NULL AND data IS NULL AND thumb IS NULL
             FROM mms_parts WHERE msg_id = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert!(sealed_clean);
    assert_eq!(target.mms_image_with_vault(part, false, Some(&key)).unwrap().unwrap().1, [1, 2, 3]);
    assert_eq!(target.mms_image_with_vault(part, true, Some(&key)).unwrap().unwrap().1, [4, 5, 6]);

    restore_backup_with_key(&mut target, &backup, Some(&key)).unwrap();
    let n1: i64 = target.connection().query_row("SELECT COUNT(*) FROM mms_parts", [], |r| r.get(0)).unwrap();
    assert_eq!(n1, 1);
    assert_vault_invariants(&target);
}

#[test]
fn content_match_into_plain_local_seals_the_added_attachment() {
    let key = [83; 32];
    let mut source = Store::open_in_memory(330).unwrap();
    source
        .ingest_batch(&[sms(1, 1, "AX-TESTBK-T", "Your sign-in OTP is 456210.")])
        .unwrap();
    insert_test_part(&source, 1);
    source.unlock_vault(&key).unwrap();
    source.set_vaulted(&[1], true, &key).unwrap();
    let backup = make_backup(&source);

    let mut target = Store::open_in_memory(330).unwrap();
    target
        .ingest_batch(&[sms(1, 1, "AX-TESTBK-T", "Your sign-in OTP is 456210.")])
        .unwrap();
    target.unlock_vault(&key).unwrap();

    let out = restore_backup_with_key(&mut target, &backup, Some(&key)).unwrap();
    assert_eq!(out.ingest.inserted, 0);
    assert_eq!(target.vault_thread_ids().unwrap(), vec![1]);
    let msg_sealed: bool = target
        .connection()
        .query_row("SELECT vault_record IS NOT NULL AND body = '' FROM messages WHERE id = 1", [], |r| r.get(0))
        .unwrap();
    assert!(msg_sealed);
    let (part, part_sealed): (i64, bool) = target
        .connection()
        .query_row(
            "SELECT part_id, vault_record IS NOT NULL AND name IS NULL AND data IS NULL AND thumb IS NULL
             FROM mms_parts WHERE msg_id = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert!(part_sealed);
    assert_eq!(target.mms_image_with_vault(part, false, Some(&key)).unwrap().unwrap().1, [1, 2, 3]);
    assert_eq!(target.mms_image_with_vault(part, true, Some(&key)).unwrap().unwrap().1, [4, 5, 6]);
    assert_vault_invariants(&target);
}

#[test]
fn ambiguous_trade_source_refuses_the_whole_restore() {
    let key = [84; 32];
    let ts = 1_795_336_200_001_i64;
    let body = "Nothing parsed from this text";
    let mut m1 = sms(10, 7, BROKER, body);
    m1.timestamp_ms = ts;
    let mut m2 = sms(20, 8, BROKER, body);
    m2.timestamp_ms = ts;
    let mut target = Store::open_in_memory(330).unwrap();
    target.ingest_batch(&[m1, m2]).unwrap();
    insert_test_part(&target, 10);
    target.unlock_vault(&key).unwrap();
    target.set_vaulted(&[8], true, &key).unwrap();

    let mut b_msg = sms(90, 50, BROKER, body);
    b_msg.timestamp_ms = ts;
    let portfolio: sms_types::portfolio_data::PortfolioData = serde_json::from_value(serde_json::json!({
        "stockTrades": [{
            "id": "st-amb-1", "symbol": "INFY", "exchange": "NSE", "side": "BUY",
            "quantity": 5, "price": 1500, "fees": 0, "timestampMs": ts,
            "source": "sms", "sourceSmsId": 90
        }]
    })).unwrap();
    let vt_before = vault_trades_col(&target);

    // Locked: refused with unlock text and nothing changed.
    let err_locked = target
        .restore_merge_with_key(
            &RestoreInput { messages: std::slice::from_ref(&b_msg), ..Default::default() },
            Some(&portfolio),
            None,
            None,
        )
        .unwrap_err();
    assert!(err_locked.to_string().contains(sms_store::UNLOCK_TO_MERGE));
    assert_eq!(target.message_count().unwrap(), 2);
    assert!(target.portfolio_data().unwrap().stock_trades.is_empty());

    // Unlocked: refused with typed AmbiguousTradeSource carrying count + day only, and nothing changed.
    let err = target
        .restore_merge_with_key(
            &RestoreInput { messages: std::slice::from_ref(&b_msg), ..Default::default() },
            Some(&portfolio),
            None,
            Some(&key),
        )
        .unwrap_err();
    let msg = err.to_string();
    assert!(!msg.contains(BROKER));
    assert!(!msg.contains(body));
    let (count, day, ordinary, vaulted) = match err {
        sms_store::StoreError::AmbiguousTradeSource { count, day, ordinary, vaulted } => {
            (count, day, ordinary, vaulted)
        }
        other => panic!("expected AmbiguousTradeSource, got {other:?}"),
    };
    assert_eq!((count, day.as_str(), ordinary, vaulted), (2, "22 Nov", 1, 1));
    assert_eq!(
        msg,
        "This backup matches 2 copies of a message from 22 Nov: 1 in your chats and 1 in the Vault. Delete the copy you don't want there, then restore again.",
    );
    assert_eq!(target.message_count().unwrap(), 2);
    assert!(target.portfolio_data().unwrap().stock_trades.is_empty());
    assert!(target.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades.is_empty());
    assert_eq!(vault_trades_col(&target), vt_before);

    // Deleting one duplicate allows retry to succeed cleanly.
    target.delete_messages(&[10]).unwrap();
    let ok = target
        .restore_merge_with_key(
            &RestoreInput { messages: &[b_msg], ..Default::default() },
            Some(&portfolio),
            None,
            Some(&key),
        )
        .unwrap();
    assert_eq!(ok.ingest.skipped_existing, 1);
    assert_eq!(ok.ingest.inserted, 0);
    assert_eq!(target.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades.len(), 1);
    assert_vault_invariants(&target);
}

#[test]
fn ordinary_ambiguous_trade_source_uses_ordinary_wording_without_vault() {
    let ts = 1_795_336_200_001_i64;
    let body = "Nothing parsed from this text";
    let mut m1 = sms(10, 7, BROKER, body);
    m1.timestamp_ms = ts;
    let mut m2 = sms(20, 8, BROKER, body);
    m2.timestamp_ms = ts;
    let mut target = Store::open_in_memory(330).unwrap();
    target.ingest_batch(&[m1, m2]).unwrap();

    let mut b_msg = sms(90, 50, BROKER, body);
    b_msg.timestamp_ms = ts;
    let portfolio: sms_types::portfolio_data::PortfolioData = serde_json::from_value(serde_json::json!({
        "stockTrades": [{
            "id": "st-amb-plain", "symbol": "INFY", "exchange": "NSE", "side": "BUY",
            "quantity": 5, "price": 1500, "fees": 0, "timestampMs": ts,
            "source": "sms", "sourceSmsId": 90
        }]
    })).unwrap();

    let err = target
        .restore_merge_with_key(
            &RestoreInput { messages: std::slice::from_ref(&b_msg), ..Default::default() },
            Some(&portfolio),
            None,
            None,
        )
        .unwrap_err();
    let msg = err.to_string();
    assert!(!msg.contains(BROKER));
    assert!(!msg.contains(body));
    assert!(!msg.contains("Vault"));
    assert_eq!(
        msg,
        "This backup matches 2 copies of a message from 22 Nov. Open that conversation, delete the copy you don't want, then restore again.",
    );
    match err {
        sms_store::StoreError::AmbiguousTradeSource { count, day, ordinary, vaulted } => {
            assert_eq!((count, day.as_str(), ordinary, vaulted), (2, "22 Nov", 2, 0));
        }
        other => panic!("expected AmbiguousTradeSource, got {other:?}"),
    }

    // All local candidates vaulted -> Vault wording, ordinary = 0, vaulted = 2.
    let key = [86; 32];
    target.unlock_vault(&key).unwrap();
    target.set_vaulted(&[7, 8], true, &key).unwrap();
    let err_vaulted = target
        .restore_merge_with_key(
            &RestoreInput { messages: &[b_msg], ..Default::default() },
            Some(&portfolio),
            None,
            Some(&key),
        )
        .unwrap_err();
    let msg_vaulted = err_vaulted.to_string();
    assert!(!msg_vaulted.contains(BROKER));
    assert!(!msg_vaulted.contains(body));
    assert_eq!(
        msg_vaulted,
        "This backup matches 2 copies of a vaulted message from 22 Nov. Open the Vault, delete the copy you don't want, then restore again.",
    );
    match err_vaulted {
        sms_store::StoreError::AmbiguousTradeSource { count, day, ordinary, vaulted } => {
            assert_eq!((count, day.as_str(), ordinary, vaulted), (2, "22 Nov", 0, 2));
        }
        other => panic!("expected AmbiguousTradeSource, got {other:?}"),
    }
}

#[test]
fn ambiguous_message_without_trade_still_restores() {
    let key = [85; 32];
    let ts = 1_795_336_200_001_i64;
    let body = "Nothing parsed from this text";
    let mut m1 = sms(10, 7, BROKER, body);
    m1.timestamp_ms = ts;
    let mut m2 = sms(20, 8, BROKER, body);
    m2.timestamp_ms = ts;
    let mut target = Store::open_in_memory(330).unwrap();
    target.ingest_batch(&[m1, m2]).unwrap();
    target.unlock_vault(&key).unwrap();
    target.set_vaulted(&[8], true, &key).unwrap();

    let mut b_msg = sms(90, 50, BROKER, body);
    b_msg.timestamp_ms = ts;
    let empty = sms_types::portfolio_data::PortfolioData::default();
    let out = target
        .restore_merge_with_key(
            &RestoreInput { messages: &[b_msg], ..Default::default() },
            Some(&empty),
            None,
            Some(&key),
        )
        .unwrap();
    assert_eq!(out.ingest.skipped_existing, 1);
    assert_eq!(out.ingest.inserted, 0);
    assert_vault_invariants(&target);
}

/// A vault made before hybrid keys (snipt 1.2.0 key, test key [5; 32]) switches to a hybrid
/// key on unlock; messages sealed under the old key still open.
#[test]
fn unlock_upgrades_an_x25519_vault_key_to_hybrid() {
    let legacy: sms_crypto::message_vault::DropKey = serde_json::from_str(r#"{"public":[188,11,20,59,179,186,190,95,110,61,5,63,178,195,112,76,111,138,32,163,9,238,4,145,218,20,169,43,128,70,215,46],"wrappedPrivate":[37,250,189,148,218,197,126,147,43,225,115,110,36,86,40,12,225,19,189,35,33,236,191,230,237,17,118,226,77,213,55,244,215,18,26,173,77,50,244,104,241,209,116,127,181,33,68,155,215,127,130,152,184,126,95,62,171,245,111,164]}"#).unwrap();
    let key = [5; 32];
    let mut s = store();
    s.connection().execute(
        "INSERT INTO vault_keys(public, wrapped_private, active) VALUES (?1, ?2, 1)",
        rusqlite::params![legacy.public.as_slice(), legacy.wrapped_private],
    ).unwrap();
    s.connection().execute("INSERT INTO vault_threads(thread_id) VALUES (9)", []).unwrap();
    s.ingest_batch(&[sms(10, 9, "AX-TESTBK-T", "sealed before the upgrade")]).unwrap();
    let old = s.vault_archive().unwrap().records[&10].record.clone();
    assert!(old.drop_box && old.public == legacy.public);

    s.unlock_vault(&key).unwrap();
    s.unlock_vault(&key).unwrap(); // second unlock keeps the same hybrid key
    let keys = s.vault_archive().unwrap().keys;
    assert_eq!(keys.len(), 2);
    let hybrid = keys.iter().find(|k| k.is_hybrid()).unwrap();

    s.ingest_batch(&[sms(11, 9, "AX-TESTBK-T", "sealed after the upgrade")]).unwrap();
    let new = s.vault_archive().unwrap().records[&11].record.clone();
    assert!(new.drop_box && new.public == hybrid.public);

    s.set_vaulted(&[9], false, &key).unwrap();
    let bodies: Vec<String> = s.all_messages().unwrap().into_iter()
        .filter(|m| m.thread_id == 9).map(|m| m.body).collect();
    assert!(bodies.contains(&"sealed before the upgrade".to_string()));
    assert!(bodies.contains(&"sealed after the upgrade".to_string()));
}
