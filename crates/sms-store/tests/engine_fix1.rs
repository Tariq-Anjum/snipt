//! Engine correction round 1: trade parsing guards, hidden SMS trades, SET NULL links, tolerant restore,
//! legacy portfolio import, and tab / OTP chip following incoming messages only.

#[path = "support/pre_vault_schema.rs"]
mod pre_vault_schema;

use serde_json::json;
use sms_store::{RestoreInput, Store};
use sms_types::portfolio_data::{PortfolioChange, PortfolioData};
use sms_types::{InboxTab, RawSms};

const TZ: i32 = 330;
const NOW: i64 = 1_795_336_200_000;
const GOOD_TRADE: &str =
    "NSE trade executed. BOUGHT 5 shares of INFY on NSE at avg price INR 1500 via Zerodha.";

fn raw(id: i64, thread_id: i64, sender: &str, body: &str, outgoing: bool) -> RawSms {
    serde_json::from_value(json!({
        "id": id, "threadId": thread_id, "simSlot": 0, "sender": sender, "body": body,
        "timestampMs": NOW + id, "isKnownContact": false, "isOutgoing": outgoing
    }))
    .unwrap()
}

fn change(value: serde_json::Value) -> PortfolioChange {
    serde_json::from_value(value).unwrap()
}

fn broker(id: i64, body: &str) -> RawSms {
    raw(id, id, "AX-ZERODHA-T", body, false)
}

#[test]
fn rejected_cancelled_and_marketing_alerts_create_no_trade() {
    let mut store = Store::open_in_memory(TZ).unwrap();
    store
        .ingest_batch(&[
            broker(1, "Your order to BUY 10 shares of INFY @ 1845.00 on NSE has been REJECTED."),
            broker(2, "Order cancelled: SELL 5 shares of TCS at Rs 3900"),
            broker(3, "Reminder: you can buy 10 shares of ITC at Rs 450 with Zerodha today"),
            broker(4, "You bought 5 shares in your demat at Rs 250"),
            broker(5, GOOD_TRADE),
        ])
        .unwrap();
    let trades = store.portfolio_data().unwrap().stock_trades;
    assert_eq!(trades.len(), 1);
    assert_eq!(trades[0].symbol, "INFY");
}

#[test]
fn hidden_sms_trade_leaves_the_portfolio_and_restores_hidden() {
    let mut store = Store::open_in_memory(TZ).unwrap();
    store.ingest_batch(&[broker(1, GOOD_TRADE)]).unwrap();
    let id = "sms-trd-1-INFY";
    store
        .update_portfolio_data(&change(json!({"kind": "hideTrade", "id": id, "hidden": true})), NOW)
        .unwrap();
    let data = store.portfolio_data().unwrap();
    assert!(data.stock_trades[0].hidden);
    let summary =
        sms_engine::stocks::compute_stock_portfolio(&data.stock_trades, &Default::default());
    assert!(serde_json::to_value(&summary).unwrap()["holdings"].as_array().unwrap().is_empty());

    // Restoring the same data into a fresh store re-ingests the message but keeps the trade hidden.
    let messages = store.all_messages().unwrap();
    let mut other = Store::open_in_memory(TZ).unwrap();
    other
        .restore_merge_with_portfolio(
            &RestoreInput {
                messages: &messages,
                archived_thread_ids: &[],
                blocked_senders: &[],
                completed_reminder_ids: &[],
                settings: &[],
                vault_thread_ids: &[],
            },
            Some(&data),
        )
        .unwrap();
    assert!(other.portfolio_data().unwrap().stock_trades[0].hidden);
    // Showing it again brings the holding back.
    other
        .update_portfolio_data(&change(json!({"kind": "hideTrade", "id": id, "hidden": false})), NOW)
        .unwrap();
    assert!(!other.portfolio_data().unwrap().stock_trades[0].hidden);
}

#[test]
fn deleting_the_broker_sms_keeps_the_trade() {
    let mut store = Store::open_in_memory(TZ).unwrap();
    store.ingest_batch(&[broker(1, GOOD_TRADE)]).unwrap();
    store.delete_messages(&[1]).unwrap();
    let trades = store.portfolio_data().unwrap().stock_trades;
    assert_eq!(trades.len(), 1);
    assert_eq!(trades[0].source_sms_id, None);
    // The orphan is now removable by the user.
    store
        .update_portfolio_data(&change(json!({"kind": "deleteTrade", "id": trades[0].id})), NOW)
        .unwrap();
    assert!(store.portfolio_data().unwrap().stock_trades.is_empty());
}

#[test]
fn v11_rebuilds_sms_trades_and_keeps_manual_ones() {
    let dir = std::env::temp_dir().join(format!("snipt-fix1-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("v10.db");
    let _ = std::fs::remove_file(&path);
    {
        let mut store = Store::open(&path, TZ).unwrap();
        store.ingest_batch(&[broker(1, GOOD_TRADE)]).unwrap();
        pre_vault_schema::remove_v14(store.connection());
        // A v10 database: CASCADE table holding a trade an older parser wrongly kept, plus a manual one.
        store
            .connection()
            .execute_batch(&format!(
                "DROP TABLE stock_trades; DROP TABLE stock_ltp; DROP TABLE manual_transactions;
                 DROP TABLE txn_overrides; DROP TABLE savings_goals; {}
                 INSERT INTO stock_trades(id,symbol,exchange,side,quantity,price_per_share,charges,timestamp_ms,source,source_sms_id)
                   VALUES ('sms-trd-1-IN','IN','NSE','BUY',5,250,0,{NOW},'sms',1);
                 INSERT INTO stock_trades(id,symbol,exchange,side,quantity,price_per_share,charges,timestamp_ms,source)
                   VALUES ('manual-1','TCS','NSE','BUY',1,3000,0,{NOW},'manual');
                 PRAGMA user_version = 10;",
                sms_store::schema::SCHEMA_V10
            ))
            .unwrap();
    }
    let store = Store::open(&path, TZ).unwrap();
    let mut ids: Vec<_> = store
        .portfolio_data()
        .unwrap()
        .stock_trades
        .into_iter()
        .map(|trade| trade.id)
        .collect();
    ids.sort();
    assert_eq!(ids, ["manual-1", "sms-trd-1-INFY"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn restore_skips_invalid_portfolio_entries_but_keeps_messages() {
    let portfolio: PortfolioData = serde_json::from_value(json!({
        "stockTrades": [
            {"id": "t-ok", "symbol": "ITC", "exchange": "NSE", "side": "BUY", "quantity": 1, "price": 400,
             "fees": 0, "timestampMs": NOW, "source": "manual"},
            {"id": "t-bad", "symbol": "BAD SYMBOL", "exchange": "NSE", "side": "BUY", "quantity": 1,
             "price": 400, "fees": 0, "timestampMs": NOW, "source": "manual"}
        ],
        "savingsGoals": [
            {"id": "g-ok", "title": "Trip", "nickname": "Trip", "targetAmount": 2000, "savedAmount": 10,
             "startDateIso": "2026-12-01", "targetDateIso": "2027-02-01"},
            {"id": "g-bad", "title": " ", "nickname": "", "targetAmount": 2000, "savedAmount": 10,
             "startDateIso": "2026-12-01", "targetDateIso": "2027-02-01"}
        ]
    }))
    .unwrap();
    let messages = [raw(1, 1, "AX-HDFCBK-S", "Rs 100 debited from a/c XX4444 at CAFE", false)];
    let mut store = Store::open_in_memory(TZ).unwrap();
    let outcome = store
        .restore_merge_with_portfolio(
            &RestoreInput {
                messages: &messages,
                archived_thread_ids: &[],
                blocked_senders: &[],
                completed_reminder_ids: &[],
                settings: &[],
                vault_thread_ids: &[],
            },
            Some(&portfolio),
        )
        .unwrap();
    assert_eq!((outcome.ingest.inserted, outcome.skipped_portfolio), (1, 2));
    let data = store.portfolio_data().unwrap();
    assert_eq!((data.stock_trades.len(), data.savings_goals.len()), (1, 1));
}

#[test]
fn legacy_import_merges_skips_invalid_and_is_idempotent() {
    let mut store = Store::open_in_memory(TZ).unwrap();
    store
        .ingest_batch(&[raw(5, 5, "AX-HDFCBK-S", "Rs 10 debited from a/c XX4444 at CAFE", false)])
        .unwrap();
    store
        .update_portfolio_data(&change(json!({"kind": "setPrice", "symbol": "INFY", "price": 2000})), NOW)
        .unwrap();
    let legacy = json!({
        "stockTrades": [
            {"id": "st-sms", "symbol": "TCS", "exchange": "NSE", "side": "BUY", "quantity": 2, "price": 3500,
             "fees": 10, "timestampMs": NOW, "source": "sms", "sourceSmsId": 77},
            {"id": "trd-100", "symbol": "TCS", "exchange": "NSE", "side": "BUY", "quantity": 2, "price": 3500,
             "fees": 10, "timestampMs": NOW, "source": "manual", "sourceBody": "pasted text"},
            {"id": "sms-trd-3-INFY", "symbol": "INFY", "exchange": "NSE", "side": "BUY", "quantity": 1,
             "price": 1500, "fees": 0, "timestampMs": NOW, "source": "sms"},
            {"id": "st-bad", "symbol": "NOT OK", "exchange": "NSE", "side": "BUY", "quantity": 1,
             "price": 10, "fees": 0, "timestampMs": NOW, "source": "manual"},
            {"id": "st-broken"}
        ],
        "stockLtp": {"INFY": 1900, "TCS": {"price": 3600, "updatedAtMs": NOW}, "ITC": "x"},
        "manualTransactions": [
            {"id": "m-1", "direction": "Debit", "amount": 40, "category": "Food", "note": "Tea", "timestampMs": NOW},
            {"id": "m-2", "direction": "Debit", "amount": 0, "category": "Food", "note": "Zero", "timestampMs": NOW}
        ],
        "txnOverrides": {"sms-5": {"note": "mine", "flagged": true}, "sms-6": 5, "sms-99": {"note": "gone"}},
        "savingsGoals": [
            {"id": "g-1", "title": "Trip", "nickname": "Trip", "targetAmount": 2000, "savedAmount": 10,
             "startDateIso": "2026-12-01", "targetDateIso": "2027-02-01"},
            {"id": "g-2", "title": "", "nickname": "", "targetAmount": 2000, "savedAmount": 10,
             "startDateIso": "2026-12-01", "targetDateIso": "2027-02-01"}
        ],
        "epfBalance": 5000
    })
    .to_string();
    let first = store.import_legacy_portfolio(&legacy, NOW).unwrap();
    assert_eq!((first.imported, first.skipped), (8, 7));
    let again = store.import_legacy_portfolio(&legacy, NOW).unwrap();
    assert_eq!((again.imported, again.skipped), (0, 7));
    let data = store.portfolio_data().unwrap();
    assert_eq!(data.stock_ltp["INFY"].price, 2000.0);
    assert_eq!(data.stock_trades.len(), 3);
    let trade = data.stock_trades.iter().find(|t| t.id == "trd-100").unwrap();
    assert_eq!(trade.id, "trd-100");
    assert_eq!(trade.source, sms_types::stocks::TradeSource::Manual);
    assert_eq!(trade.source_sms_id, None);
    assert_eq!(trade.source_body, None);
    let key = [42; 32];
    store.unlock_vault(&key).unwrap();
    assert_eq!(store.portfolio_data().unwrap().stock_trades.len(), 3);
    let unlocked = store.portfolio_data_with_vault(Some(&key)).unwrap().stock_trades;
    assert_eq!(unlocked.len(), 3);
    assert!(unlocked.iter().filter(|t| t.id != "trd-100").all(|t| {
        t.source == sms_types::stocks::TradeSource::Sms && t.source_sms_id.is_none()
    }));
    assert_eq!(data.manual_transactions.len(), 1);
    assert_eq!(data.savings_goals.len(), 1);
    assert_eq!(data.epf_balance, Some(5000.0));
    assert_eq!(data.txn_overrides["sms-5"].flagged, Some(true));
    assert!(store.import_legacy_portfolio("[]", NOW).is_err());
    assert!(store.import_legacy_portfolio("not json", NOW).is_err());
}

#[test]
fn own_messages_never_move_a_thread_or_show_the_otp_chip() {
    let mut store = Store::open_in_memory(TZ).unwrap();
    store
        .ingest_batch(&[
            raw(1, 1, "AX-TESTBK-T", "INR 50 credited to A/c XX1024.", false),
            raw(2, 1, "AX-TESTBK-T", "Your OTP is 123456, forwarding it to you", true),
        ])
        .unwrap();
    let counts = store.inbox_counts(None).unwrap();
    assert_eq!(counts.tabs[&InboxTab::Banking], 1);
    assert_eq!(counts.tabs[&InboxTab::Otp], 0);
    assert_eq!(counts.latest_otp_ts, None);
}
