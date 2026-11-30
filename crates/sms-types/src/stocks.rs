use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "UPPERCASE")]
pub enum StockExchange {
    Nse,
    Bse,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "UPPERCASE")]
pub enum TradeSide {
    Buy,
    Sell,
    Dividend,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TradeSource {
    Sms,
    Manual,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StockTrade {
    pub id: String,
    pub symbol: String,
    pub company_name: Option<String>,
    pub exchange: StockExchange,
    pub side: TradeSide,
    pub quantity: f64,
    pub price: f64,
    pub fees: f64,
    pub timestamp_ms: i64,
    pub broker: Option<String>,
    pub note: Option<String>,
    pub source: TradeSource,
    pub source_sms_id: Option<i64>,
    pub source_body: Option<String>,
    /// An SMS-derived trade the user removed from the portfolio; ingest keeps it hidden.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
}
