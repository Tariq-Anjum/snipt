use sms_store::Store;
use sms_types::RawSms;
use sms_types::portfolio_data::PortfolioChange;
use snipt_lib::core::Core;

fn change(json: serde_json::Value) -> PortfolioChange {
    serde_json::from_value(json).unwrap()
}

#[test]
fn v2_backup_keeps_finance_and_remaps_sms_links() {
    use serde_json::json;
    let raw: RawSms = serde_json::from_value(json!({
        "id": 1, "threadId": 1, "simSlot": 0, "sender": "AX-ZERDHA-T",
        "body": "NSE trade executed. BOUGHT 5 shares of INFY on NSE at avg price INR 1500 via Zerodha.",
        "timestampMs": 1795336200000_i64, "isKnownContact": false, "isOutgoing": false
    })).unwrap();
    let mut store = Store::open_in_memory(330).unwrap();
    store.ingest_batch(&[raw.clone()]).unwrap();
    let mut core = Core::new(store);
    for op in [
        json!({"kind":"saveTrade","trade":{"id":"manual-one","exchange":"NSE","symbol":"INFY","side":"SELL",
            "quantity":2,"price":1900,"fees":20,"timestampMs":1795336300000_i64,"source":"manual"}}),
        json!({"kind":"setPrice","symbol":"INFY","price":2000}),
        json!({"kind":"saveTransaction","transaction":{"id":"cash-one","direction":"Debit","amount":40,"note":"Tea",
            "category":"Food","timestampMs":1795336300000_i64}}),
        json!({"kind":"setOverride","id":"sms-1","value":{"note":"broker test","flagged":true}}),
        json!({"kind":"saveGoal","goal":{"id":"goal-one","title":"Trip","nickname":"Trip","savedAmount":1000,
            "targetAmount":2000,"startDateIso":"2026-12-01","targetDateIso":"2027-02-01"}}),
        json!({"kind":"setEpf","balance":42000}),
    ] {
        core.update_portfolio_data(&change(op)).unwrap();
    }
    let portfolio = serde_json::to_value(core.stock_portfolio().unwrap()).unwrap();
    assert_eq!(portfolio["totalRealizedPnl"], 780.0);
    assert_eq!(portfolio["totalUnrealizedPnl"], 1500.0);
    assert_eq!(portfolio["estimatedTax"], 156.0);

    let backup = core.backup_create("fixture-passphrase").unwrap();
    let plain =
        sms_crypto::restore_encrypted_backup(&backup.content, "fixture-passphrase").unwrap();
    assert_eq!(plain.schema_version, 2);
    let mut other = Store::open_in_memory(330).unwrap();
    other
        .ingest_batch(&[RawSms {
            body: "Collision with archived id".into(),
            ..raw
        }])
        .unwrap();
    let mut target = Core::new(other);
    assert_eq!(
        target
            .backup_restore(&backup.content, "fixture-passphrase")
            .unwrap()
            .remapped_messages,
        1
    );
    target
        .backup_restore(&backup.content, "fixture-passphrase")
        .unwrap();
    assert_restored(&target);
}

fn assert_restored(core: &Core) {
    let data = core.portfolio_data().unwrap();
    assert_eq!(data.stock_trades.len(), 2);
    let trade = data
        .stock_trades
        .iter()
        .find(|trade| trade.source_sms_id.is_some())
        .unwrap();
    assert_ne!(trade.source_sms_id, Some(1));
    assert_eq!(data.stock_ltp["INFY"].price, 2000.0);
    assert_eq!(data.manual_transactions[0].amount, 40.0);
    assert_eq!(data.savings_goals[0].target_amount, 2000.0);
    assert_eq!(data.epf_balance, Some(42_000.0));
    assert_eq!(
        data.txn_overrides[&format!("sms-{}", trade.source_sms_id.unwrap())].flagged,
        Some(true)
    );
    assert!(!data.txn_overrides.contains_key("sms-1"));
}

#[test]
fn pending_unlinked_trade_round_trips_through_ordinary_backup_and_seals_on_vault_create() {
    use serde_json::json;
    use zeroize::Zeroizing;

    let legacy = json!({
        "stockTrades": [{
            "id": "sms-trd-99-PRIVSTOCK",
            "symbol": "PRIVSTOCK",
            "companyName": "PRIVSTOCK",
            "exchange": "NSE",
            "side": "BUY",
            "quantity": 5,
            "price": 1500,
            "fees": 0,
            "timestampMs": 1795336200000_i64,
            "broker": "Zerodha",
            "note": "pending backup note",
            "source": "sms",
            "sourceBody": "BOUGHT 5 PRIVSTOCK"
        }]
    }).to_string();

    let mut source = Core::new(Store::open_in_memory(330).unwrap());
    let report = source.import_legacy_portfolio(&legacy).unwrap();
    assert_eq!((report.imported, report.skipped, report.pending), (0, 0, 1));
    assert!(source.portfolio_data().unwrap().stock_trades.is_empty());

    let backup = source.backup_create("pending-passphrase").unwrap();
    let plain = sms_crypto::restore_encrypted_backup(&backup.content, "pending-passphrase").unwrap();
    assert_eq!(plain.schema_version, 2);
    assert!(plain.vault.is_none());
    let backed_up = &plain.portfolio.unwrap().stock_trades;
    assert_eq!(backed_up.len(), 1);
    assert_eq!(backed_up[0].symbol, "PRIVSTOCK");
    assert_eq!(backed_up[0].note.as_deref(), Some("pending backup note"));

    let mut target = Core::new(Store::open_in_memory(330).unwrap());
    let first = target.backup_restore(&backup.content, "pending-passphrase").unwrap();
    assert_eq!(first.skipped_portfolio, 0);
    // Restored as pending (unsealed), so still hidden before vault setup and included in next backup.
    assert!(target.portfolio_data().unwrap().stock_trades.is_empty());
    let again = target.backup_create("pending-passphrase").unwrap();
    let again_plain = sms_crypto::restore_encrypted_backup(&again.content, "pending-passphrase").unwrap();
    assert_eq!(again_plain.portfolio.unwrap().stock_trades.len(), 1);
    // Re-restoring the same backup is idempotent.
    target.backup_restore(&backup.content, "pending-passphrase").unwrap();

    // First vault creation (PIN setup) seals it and moves it out of ordinary portfolio backup.
    let key = [73; 32];
    target.set_vault_session_with_wrap(60_000, Some(Zeroizing::new(key)), Some("pin-wrap")).unwrap();
    target.set_vault_session(0, None).unwrap();
    assert!(target.portfolio_data().unwrap().stock_trades.is_empty());
    let vaulted_backup = target.backup_create("pending-passphrase").unwrap();
    let vaulted_plain = sms_crypto::restore_encrypted_backup(&vaulted_backup.content, "pending-passphrase").unwrap();
    assert_eq!(vaulted_plain.schema_version, 3);
    assert!(vaulted_plain.portfolio.unwrap().stock_trades.is_empty());
    assert_eq!(vaulted_plain.vault.unwrap().unlinked_trades.len(), 1);

    target.set_vault_session(60_000, Some(Zeroizing::new(key))).unwrap();
    let revealed = target.portfolio_data().unwrap().stock_trades;
    assert_eq!(revealed.len(), 1);
    assert_eq!(revealed[0].note.as_deref(), Some("pending backup note"));
}
