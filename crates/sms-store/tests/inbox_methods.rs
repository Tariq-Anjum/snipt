use sms_engine::inbox::InboxFilter;
use sms_store::Store;
use sms_types::payment_methods::{AccountKind, PaymentMethodOverride};
use sms_types::{InboxTab, PaymentCycleConfig, RawSms};

fn sms(id: i64, thread: i64, sim: u8, sender: &str, body: &str) -> RawSms {
    serde_json::from_value(serde_json::json!({
        "id": id, "threadId": thread, "simSlot": sim, "sender": sender, "body": body,
        "timestampMs": 1_795_336_200_000_i64 + id, "isKnownContact": false, "isOutgoing": false
    }))
    .unwrap()
}

#[test]
fn latest_message_sets_tab_and_counts_use_latest_sim() {
    let mut store = Store::open_in_memory(330).unwrap();
    store
        .ingest_batch(&[
            sms(1, 1, 0, "AX-TESTBK-T", "Your sign-in OTP is 456210."),
            sms(2, 2, 1, "VM-FKART-T", "Your order has been delivered."),
            sms(3, 1, 1, "AX-TESTBK-T", "INR 50 credited to A/c XX1024."),
        ])
        .unwrap();
    let counts = store.inbox_counts(Some(1)).unwrap();
    assert_eq!(counts.tabs[&InboxTab::Banking], 1);
    assert_eq!(counts.tabs[&InboxTab::Transactions], 1);
    assert_eq!(counts.tabs[&InboxTab::All], 2);
    assert_eq!(counts.tabs[&InboxTab::Otp], 0);
    assert_eq!(
        store.inbox_counts(Some(0)).unwrap().latest_otp_ts,
        Some(1_795_336_200_001)
    );
    assert!(store.inbox_counts(Some(1)).unwrap().latest_otp_ts.is_none());
    let banking = InboxFilter::Tab(InboxTab::Banking);
    assert_eq!(
        store
            .threads_page(banking, Some(1), None, 50)
            .unwrap()
            .threads[0]
            .thread_id,
        1
    );
    assert_eq!(
        store.search(banking, Some(1), "credited", 50).unwrap()[0].thread_id,
        1
    );
    assert!(
        store
            .search(InboxFilter::Tab(InboxTab::Vault), None, "", 50)
            .unwrap()
            .is_empty()
    );
    store.set_archived(1, true).unwrap();
    assert_eq!(
        store.inbox_counts(None).unwrap().tabs[&InboxTab::Banking],
        0
    );
}

#[test]
fn masked_accounts_merge_only_for_same_bank_and_overrides_follow_unique_mask() {
    let mut store = Store::open_in_memory(330).unwrap();
    store
        .ingest_batch(&[
            sms(
                1,
                1,
                0,
                "AX-HDFCMP-S",
                "INR 500 spent on Credit Card ...123. Avl Lmt INR 21000.",
            ),
            sms(
                2,
                2,
                0,
                "AX-ICICIB-T",
                "INR 850 spent on Card no. XX123. Avl Lmt INR 51000.",
            ),
        ])
        .unwrap();
    let card = store
        .payment_methods()
        .unwrap()
        .into_iter()
        .find(|m| m.bank == "HDFC Bank")
        .unwrap();
    store
        .set_payment_method_override(
            &card.id,
            Some(PaymentMethodOverride {
                due_day: Some(20),
                total_credit_limit: Some(31_000.0),
                ..Default::default()
            }),
        )
        .unwrap();
    store.ingest_batch(&[
        sms(3, 3, 0, "AX-HDFCBK-T", "INR 250 spent via HDFC Credit Card XX9123 at Big Bazaar. Avbl credit lmt INR 20800."),
        sms(4, 3, 0, "AX-HDFCBK-T", "Your credit card XX9123 statement date 02-Dec, payment due date 22-Dec. Total Credit Limit INR 30000."),
        sms(5, 4, 0, "AX-SBIBNK-S", "Avl bal in A/c XX9040 is INR -250.00."),
    ]).unwrap();
    let methods = store.payment_methods().unwrap();
    let card = methods.iter().find(|m| m.bank == "HDFC Bank").unwrap();
    assert_eq!(methods.len(), 3);
    assert_eq!(card.kind, AccountKind::CreditCard);
    assert_eq!(card.last_digits.as_deref(), Some("9123"));
    assert_eq!((card.statement_day, card.due_day), (Some(2), Some(20)));
    assert_eq!(card.total_credit_limit, Some(31_000.0));
    assert_eq!(card.available_credit_limit, Some(20_800.0));
    assert_eq!(card.latest_balance, None);
    assert_eq!(
        methods
            .iter()
            .find(|m| m.bank == "SBI")
            .unwrap()
            .latest_balance,
        Some(-250.0)
    );
    store.set_payment_method_override(&card.id, None).unwrap();
    let card = store
        .payment_methods()
        .unwrap()
        .into_iter()
        .find(|m| m.bank == "HDFC Bank")
        .unwrap();
    assert_eq!(card.due_day, Some(22));
    assert_eq!(card.total_credit_limit, Some(30_000.0));
    let fin = store
        .finance_summary(&PaymentCycleConfig::default(), 1_795_336_201_000, false)
        .unwrap();
    assert_eq!(fin.account_balances.len(), 2);
    assert_eq!(
        fin.transactions
            .iter()
            .find(|txn| txn.sms_id == 1)
            .unwrap()
            .txn
            .account_last4
            .as_deref(),
        Some("9123")
    );
    assert_eq!(
        fin.transactions
            .iter()
            .find(|txn| txn.sms_id == 2)
            .unwrap()
            .txn
            .account_last4
            .as_deref(),
        Some("123")
    );
}

#[test]
fn failed_alert_creates_no_debit_but_reversal_credits() {
    use sms_engine::finance::extract_transaction;
    assert!(
        extract_transaction(
            "Purchase of INR 2499 on Card no. XX1234 was declined. No amount charged."
        )
        .is_none()
    );
    let reversal =
        extract_transaction("Rs 125 UPI debit reversed to your A/c XX812 as transaction failed.")
            .unwrap();
    assert_eq!(reversal.direction, sms_types::TxnDirection::Credit);
    for mask in [
        "XX123",
        "****123",
        "A/c no. XXXXXXX123",
        "ending 123",
        "a/c *123",
        "ac x123",
        "A/c ...123",
    ] {
        let body = format!("INR 22 credited to {mask}.");
        assert_eq!(
            extract_transaction(&body).unwrap().account_last4.as_deref(),
            Some("123"),
            "{mask}"
        );
    }
}
