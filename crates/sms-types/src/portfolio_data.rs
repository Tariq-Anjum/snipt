use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::TxnDirection;
use crate::stocks::StockTrade;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StockLtp {
    pub price: f64,
    pub updated_at_ms: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ManualTransaction {
    pub id: String,
    pub direction: TxnDirection,
    pub amount: f64,
    pub category: String,
    pub note: String,
    pub timestamp_ms: i64,
    pub date_iso: Option<String>,
    pub payment_method: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TransactionOverride {
    pub category: Option<String>,
    pub subcategory: Option<String>,
    pub note: Option<String>,
    pub flagged: Option<bool>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SavingsGoal {
    pub id: String,
    pub title: String,
    pub nickname: String,
    pub target_amount: f64,
    pub saved_amount: f64,
    pub start_date_iso: String,
    pub target_date_iso: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct PortfolioData {
    pub stock_trades: Vec<StockTrade>,
    pub stock_ltp: BTreeMap<String, StockLtp>,
    pub manual_transactions: Vec<ManualTransaction>,
    pub txn_overrides: BTreeMap<String, TransactionOverride>,
    pub savings_goals: Vec<SavingsGoal>,
    pub epf_balance: Option<f64>,
    pub payment_method_overrides: BTreeMap<String, crate::payment_methods::PaymentMethodOverride>,
}

/// Outcome of a portfolio merge (restore or legacy import).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PortfolioMergeReport {
    /// Records written; records that already existed are not counted.
    pub imported: usize,
    /// Records dropped because they failed validation.
    pub skipped: usize,
    /// Unlinked SMS trades saved unsealed until a vault key is created.
    #[serde(default)]
    pub pending: usize,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PortfolioChange {
    SaveTrade {
        trade: StockTrade,
    },
    DeleteTrade {
        id: String,
    },
    /// Hides (or shows again) a trade the SMS parser created; ingest keeps it hidden.
    HideTrade {
        id: String,
        hidden: bool,
    },
    SetPrice {
        symbol: String,
        price: f64,
    },
    SaveTransaction {
        transaction: ManualTransaction,
    },
    DeleteTransaction {
        id: String,
    },
    SetOverride {
        id: String,
        value: Option<TransactionOverride>,
    },
    SaveGoal {
        goal: SavingsGoal,
    },
    DeleteGoal {
        id: String,
    },
    SetEpf {
        balance: f64,
    },
}
