use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub enum AccountKind {
    Account,
    CreditCard,
    DebitCard,
    Wallet,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PaymentMethodOverride {
    pub statement_day: Option<u8>,
    pub due_day: Option<u8>,
    pub available_credit_limit: Option<f64>,
    pub total_credit_limit: Option<f64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PaymentMethodDetails {
    pub id: String,
    pub bank: String,
    pub last_digits: Option<String>,
    pub kind: AccountKind,
    pub statement_day: Option<u8>,
    pub due_day: Option<u8>,
    pub latest_balance: Option<f64>,
    pub balance_updated_at_ms: Option<i64>,
    pub available_credit_limit: Option<f64>,
    pub total_credit_limit: Option<f64>,
}
