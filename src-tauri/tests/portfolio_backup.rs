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
