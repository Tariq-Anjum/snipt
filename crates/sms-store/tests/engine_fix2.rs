//! Engine correction round 2: v13 re-analysis, card repayments and own-money transfers outside spend and
//! income, due reminders feeding the billing cycle, stable account identity.

#[path = "support/pre_vault_schema.rs"]
mod pre_vault_schema;

use sms_store::Store;
use sms_types::payment_methods::AccountKind;
use sms_types::{InboxTab, PaymentCycleConfig, RawSms, TxnKind};

const TZ: i32 = 330;
const NOW: i64 = 1_795_336_200_000;

fn raw(id: i64, sender: &str, body: &str) -> RawSms {
    serde_json::from_value(serde_json::json!({
        "id": id, "threadId": id, "simSlot": 0, "sender": sender, "body": body,
        "timestampMs": NOW + id, "isKnownContact": false, "isOutgoing": false
    }))
    .unwrap()
}

const CARD_PAID: &str = "Dear Customer, Payment of INR 5,000.00 has been received on your ICICI Bank Credit Card Account #xxx1234 on 05-JUN-26.Thank you.";
const FASTAG: &str = "Recharge of Rs. 500.00 for ICICI Bank FASTag linked veh. no. KA01AB1234 is processed on 12-Nov-26. Balance is Rs. 640.00.";
const STATEMENT: &str = "Pay Total Amount Due of Rs 18,440.00 or Minimum Amount Due of Rs 922.00 by 05-Oct-26 towards ICICI Bank Credit Card XX1234.";
const SPEND: &str = "ICICI Bank Credit Card XX1234 debited for INR 76.00 on 22-Nov-26 for UPI-151641006879-RAVI KUM.";

fn messages() -> Vec<RawSms> {
    vec![
        raw(1, "JD-ICICIB-S", CARD_PAID),
        raw(2, "JD-ICICIB-S", FASTAG),
        raw(3, "JD-ICICIB-S", STATEMENT),
        raw(4, "JD-ICICIB-S", SPEND),
        raw(
            5,
            "VM-BLINKT-T",
            "Please share 4821 OTP with our delivery partner to receive your order.",
        ),
        raw(
            6,
            "AD-VOLTAS-S",
            "Service Update: Authorised Service partner will visit on 04-Dec-26.",
        ),
    ]
}

fn assert_round2(store: &Store) {
    let fin = store
        .finance_summary(&PaymentCycleConfig::default(), NOW + 10_000, false)
        .unwrap();
    assert_eq!(fin.transactions.len(), 3);
    let kinds: Vec<_> = {
        let mut rows: Vec<_> = fin
            .transactions
            .iter()
            .map(|t| (t.sms_id, t.txn.kind))
            .collect();
        rows.sort_by_key(|row| row.0);
        rows
    };
    assert_eq!(
        kinds,
        [
            (1, Some(TxnKind::CardPayment)),
            (2, Some(TxnKind::Transfer)),
            (4, None)
        ]
    );
    assert_eq!((fin.total_credits, fin.total_debits), (0.0, 76.0));
    let methods = store.payment_methods().unwrap();
    let card = methods
        .iter()
        .find(|m| m.kind == AccountKind::CreditCard)
        .unwrap();
    assert_eq!(
        (card.last_digits.as_deref(), card.due_day),
        (Some("1234"), Some(5))
    );
    assert!(
        methods
            .iter()
            .any(|m| m.kind == AccountKind::Wallet && m.latest_balance == Some(640.0))
    );
    let counts = store.inbox_counts(None).unwrap();
    assert_eq!(counts.tabs[&InboxTab::Banking], 4);
    assert_eq!(counts.tabs[&InboxTab::Otp], 1);
    assert_eq!(counts.tabs[&InboxTab::Transactions], 1);
}

#[test]
fn new_ingest_follows_round_two_rules() {
    let mut store = Store::open_in_memory(TZ).unwrap();
    store.ingest_batch(&messages()).unwrap();
    assert_round2(&store);
}

#[test]
fn v13_reanalyzes_rows_parsed_by_older_rules() {
    let dir = std::env::temp_dir().join(format!("snipt-fix2-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("v12.db");
    let _ = std::fs::remove_file(&path);
    {
        let mut store = Store::open(&path, TZ).unwrap();
        store.ingest_batch(&messages()).unwrap();
        pre_vault_schema::remove_v14(store.connection());
        // A v12 database as the previous parser left it: nothing extracted, every thread filed under Promotion.
        store
            .connection()
            .execute_batch(
                "UPDATE messages SET txn_json = NULL, reminder_json = NULL, otp_json = NULL;
                 DELETE FROM transactions;
                 UPDATE threads SET inbox_tab = 'Promotion';
                 PRAGMA user_version = 12;",
            )
            .unwrap();
    }
    let store = Store::open(&path, TZ).unwrap();
    assert_round2(&store);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn one_card_across_mask_styles_and_never_merged_with_a_three_digit_account() {
    let mut store = Store::open_in_memory(TZ).unwrap();
    store
        .ingest_batch(&[
            raw(1, "JD-ICICIB-S", "ICICI Bank Credit Card XX1234 debited for INR 76.00 on 22-Nov-26 for MART."),
            raw(2, "JD-ICICIB-S", "Dear Customer, Payment of INR 100.00 has been received on your ICICI Bank Credit Card Account #xxx1234 on 05-JUN-26."),
            raw(3, "JD-ICICIB-S", "Your ICICI Bank Credit Card 1234 bill due by 15 June. Total due Rs 3,300. Avl Limit: INR 20,000.00"),
            raw(4, "JD-ICICIT-S", "ICICI Bank Acct XX234 credited with Rs 4,000.00 on 30-Nov-26. Avl Bal Rs 6,000.00."),
            raw(5, "JD-ICICIT-S", "ICICI Bank Acct XX234 debited Rs. 100.00 on 01-Dec-26. Avl Bal Rs. 5,900.00."),
        ])
        .unwrap();
    let methods = store.payment_methods().unwrap();
    let cards: Vec<_> = methods
        .iter()
        .filter(|m| m.kind == AccountKind::CreditCard)
        .collect();
    let accounts: Vec<_> = methods
        .iter()
        .filter(|m| m.kind == AccountKind::Account)
        .collect();
    assert_eq!(cards.len(), 1);
    assert_eq!(
        (cards[0].last_digits.as_deref(), cards[0].due_day),
        (Some("1234"), Some(15))
    );
    assert_eq!(accounts.len(), 1);
    assert_eq!(
        (
            accounts[0].last_digits.as_deref(),
            accounts[0].latest_balance
        ),
        (Some("234"), Some(5900.0))
    );
    assert_ne!(cards[0].id, accounts[0].id);
}
