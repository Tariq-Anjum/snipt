use serde::Serialize;
use sms_types::stocks::{StockExchange, StockTrade, TradeSide, TradeSource};
use std::collections::{BTreeMap, HashMap, VecDeque};

use crate::jsre::js_regex;

js_regex!(
    dividend,
    r"\bdividend(?:\s+of)?\s+(?:rs\.?|inr|₹)\s*([\d,]+(?:\.\d{1,2})?).*?(?:for|from|of)\s+([A-Z][A-Z0-9&]{1,14})\b",
    i
);
js_regex!(
    buy,
    r"\b(?:bought|buy|purchased|demat.*credited|credited\s+with\s+\d+\s+shares?)\b",
    i
);
js_regex!(
    sell,
    r"\b(?:sold|sell|demat.*debited|debited\s+with\s+\d+\s+shares?)\b",
    i
);
js_regex!(
    qty_first,
    r"\b(\d+(?:\.\d+)?)\s*(?:qty|quantity|shares?|units?)\s*(?:of\s+)?([A-Z][A-Z0-9&-]{1,14})\b",
    i
);
js_regex!(
    symbol_first,
    r"\b(?:bought|sold|buy|sell)\s+([A-Z][A-Z0-9&-]{1,14})\s+(\d+(?:\.\d+)?)\s*(?:qty|shares?|units?)\b",
    i
);
js_regex!(
    price,
    r"(?:@\s*|at\s+(?:avg\.?\s*)?(?:price\s*)?|price\s*(?:of\s*)?)(?:rs\.?|inr|₹)?\s*([\d,]+(?:\.\d{1,2})?)",
    i
);
js_regex!(bse, r"\bBSE(?:CM)?\b", i);
js_regex!(
    execution,
    r"\b([A-Z][A-Z0-9&-]{1,14})\s+(BOUGHT|SOLD)\s+(\d+(?:\.\d+)?)\s*@\s*([\d,]+(?:\.\d{1,2})?)\b",
    i
);
js_regex!(
    scrip_fill,
    r"\bScrip\s*:\s*([A-Z0-9&-]{2,15})\s*,\s*(Buy|Sell)[- ]Qty\s*:\s*(\d+(?:\.\d+)?)\s*,\s*Price\s*:\s*([\d,]+(?:\.\d{1,2})?)\b",
    i
);

fn company(symbol: &str) -> &str {
    match symbol {
        "RELIANCE" => "Reliance Industries Ltd",
        "TCS" => "Tata Consultancy Services",
        "HDFCBANK" => "HDFC Bank Ltd",
        "INFY" => "Infosys Ltd",
        "ICICIBANK" => "ICICI Bank Ltd",
        "TATAMOTORS" => "Tata Motors Ltd",
        "ITC" => "ITC Ltd",
        "SBIN" => "State Bank of India",
        "BHARTIARTL" => "Bharti Airtel Ltd",
        "NIFTYBEES" => "Nippon India Nifty 50 BeES",
        "ZOMATO" => "Eternal (Zomato) Ltd",
        "BAJFINANCE" => "Bajaj Finance Ltd",
        "LT" => "Larsen & Toubro Ltd",
        _ => symbol,
    }
}

fn positive(raw: &str) -> Option<f64> {
    raw.replace(',', "")
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite() && *n > 0.0)
}

fn broker_for(body: &str, sender: &str) -> &'static str {
    let hint = format!("{body} {sender}").to_ascii_uppercase();
    for (tokens, label) in [
        (&["ZERODHA", "ZERDHA", "ZRODHA", "KITE"][..], "Zerodha"),
        (&["GROWW"][..], "Groww"),
        (&["UPSTOX"][..], "Upstox"),
        (&["ANGEL", "ANGBRK", "ANGONE"][..], "Angel One"),
        (&["CDSL"][..], "CDSL"),
        (&["NSDL"][..], "NSDL"),
        (&["NSE"][..], "NSE Alert"),
        (&["BSE"][..], "BSE Alert"),
    ] {
        if tokens.iter().any(|token| hint.contains(token)) {
            return label;
        }
    }
    "Broker SMS"
}

pub fn parse_stock_sms(
    body: &str,
    sender: &str,
    timestamp_ms: i64,
    sms_id: Option<i64>,
) -> Option<StockTrade> {
    let text = sms_types::js::trim(body);
    let exchange = if bse().is_match(text) {
        StockExchange::Bse
    } else {
        StockExchange::Nse
    };
    let (symbol, side, quantity, price) = trade_fields(text)?;
    let symbol = symbol.to_ascii_uppercase();
    if ["ON", "AT", "VIA", "FOR", "NSE", "BSE", "INR", "RS"].contains(&symbol.as_str()) {
        return None;
    }
    let (tag, note) = if side == TradeSide::Dividend {
        ("div", "Auto-parsed dividend SMS")
    } else {
        ("trd", "Auto-parsed from broker/exchange SMS")
    };
    Some(StockTrade {
        id: format!("sms-{tag}-{}-{symbol}", sms_id.unwrap_or(timestamp_ms)),
        company_name: Some(company(&symbol).to_owned()),
        symbol,
        exchange,
        side,
        quantity,
        price,
        fees: 0.0,
        timestamp_ms,
        broker: Some(broker_for(text, sender).into()),
        note: Some(note.into()),
        source: TradeSource::Sms,
        source_sms_id: sms_id,
        source_body: Some(text.into()),
    })
}

fn trade_fields(text: &str) -> Option<(&str, TradeSide, f64, f64)> {
    if let Some(c) = dividend().captures(text) {
        return Some((
            c.get(2)?.as_str(),
            TradeSide::Dividend,
            1.0,
            positive(&c[1])?,
        ));
    }
    if let Some(c) = execution()
        .captures(text)
        .or_else(|| scrip_fill().captures(text))
    {
        let side = if c[2].eq_ignore_ascii_case("SOLD") || c[2].eq_ignore_ascii_case("SELL") {
            TradeSide::Sell
        } else {
            TradeSide::Buy
        };
        let symbol = c.get(1)?.as_str();
        let strip_series = c[2].eq_ignore_ascii_case("BOUGHT") || c[2].eq_ignore_ascii_case("SOLD");
        let symbol = if strip_series
            && symbol.len() > 2
            && symbol
                .as_bytes()
                .get(symbol.len().saturating_sub(2)..)
                .is_some_and(|end| end.eq_ignore_ascii_case(b"EQ"))
        {
            &symbol[..symbol.len() - 2]
        } else {
            symbol
        };
        return Some((symbol, side, positive(&c[3])?, positive(&c[4])?));
    }
    let bought = buy().is_match(text);
    let sold = sell().is_match(text);
    if !bought && !sold {
        return None;
    }
    let (symbol, quantity) = if let Some(c) = qty_first().captures(text) {
        (c.get(2)?.as_str(), positive(&c[1])?)
    } else {
        let c = symbol_first().captures(text)?;
        (c.get(1)?.as_str(), positive(&c[2])?)
    };
    let side = if sold && !bought {
        TradeSide::Sell
    } else {
        TradeSide::Buy
    };
    // Price-free demat alerts do not establish a cost basis.
    Some((
        symbol,
        side,
        quantity,
        positive(&price().captures(text)?[1])?,
    ))
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Holding {
    symbol: String,
    company_name: String,
    exchange: StockExchange,
    quantity: f64,
    avg_buy_price: f64,
    ltp: f64,
    invested: f64,
    current_value: f64,
    unrealized_pnl: f64,
    unrealized_pct: f64,
    day_change_pct: f64,
    earliest_buy_ms: i64,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RealizedEvent {
    trade_id: String,
    symbol: String,
    quantity: f64,
    sell_price: f64,
    cost_basis_per_share: f64,
    realized_pnl: f64,
    is_long_term: bool,
    timestamp_ms: i64,
}

#[derive(Serialize, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct PortfolioSummary {
    holdings: Vec<Holding>,
    realized_events: Vec<RealizedEvent>,
    total_invested: f64,
    total_current_value: f64,
    total_unrealized_pnl: f64,
    total_unrealized_pct: f64,
    total_realized_pnl: f64,
    total_dividends: f64,
    net_total_pnl: f64,
    stcg_gains: f64,
    ltcg_gains: f64,
    estimated_tax: f64,
}

struct Lot {
    quantity: f64,
    cost: f64,
    timestamp_ms: i64,
}

struct Position {
    name: String,
    exchange: StockExchange,
    lots: VecDeque<Lot>,
}

fn realize(trade: &StockTrade, symbol: String, lots: &mut VecDeque<Lot>) -> Option<RealizedEvent> {
    let (mut remaining, mut matched, mut cost, mut long_term) = (trade.quantity, 0.0, 0.0, 0.0);
    while remaining > 1e-9 {
        let Some(lot) = lots.front_mut() else { break };
        let take = remaining.min(lot.quantity);
        matched += take;
        cost += take * lot.cost;
        if trade.timestamp_ms - lot.timestamp_ms >= 365 * 86_400_000 {
            long_term += take;
        }
        remaining -= take;
        lot.quantity -= take;
        if lot.quantity <= 1e-9 {
            lots.pop_front();
        }
    }
    (matched > 0.0).then(|| RealizedEvent {
        trade_id: trade.id.clone(),
        symbol,
        quantity: matched,
        sell_price: trade.price,
        cost_basis_per_share: cost / matched,
        realized_pnl: matched * trade.price - trade.fees - cost,
        is_long_term: long_term >= matched / 2.0,
        timestamp_ms: trade.timestamp_ms,
    })
}

fn holding(symbol: String, position: Position, prices: &BTreeMap<String, f64>) -> Option<Holding> {
    let quantity: f64 = position.lots.iter().map(|lot| lot.quantity).sum();
    if quantity <= 1e-6 {
        return None;
    }
    let invested: f64 = position
        .lots
        .iter()
        .map(|lot| lot.quantity * lot.cost)
        .sum();
    let avg_buy_price = invested / quantity;
    let ltp = prices.get(&symbol).copied().unwrap_or(avg_buy_price);
    let current_value = quantity * ltp;
    let unrealized_pnl = current_value - invested;
    Some(Holding {
        symbol,
        company_name: position.name,
        exchange: position.exchange,
        quantity: (quantity * 10_000.0).round() / 10_000.0,
        avg_buy_price,
        ltp,
        invested,
        current_value,
        unrealized_pnl,
        unrealized_pct: if invested > 0.0 {
            unrealized_pnl / invested * 100.0
        } else {
            0.0
        },
        day_change_pct: 0.0,
        earliest_buy_ms: position.lots.front()?.timestamp_ms,
    })
}

pub fn compute_stock_portfolio(
    trades: &[StockTrade],
    prices: &BTreeMap<String, f64>,
) -> PortfolioSummary {
    let mut trades: Vec<_> = trades.iter().collect();
    trades.sort_by_key(|trade| trade.timestamp_ms);
    let mut positions = HashMap::new();
    let mut symbols = Vec::new();
    let mut out = PortfolioSummary::default();
    for trade in trades {
        if trade.side == TradeSide::Dividend {
            out.total_dividends += trade.price;
            continue;
        }
        let symbol = trade.symbol.to_ascii_uppercase();
        let position = positions.entry(symbol.clone()).or_insert_with(|| {
            symbols.push(symbol.clone());
            Position {
                name: trade
                    .company_name
                    .clone()
                    .filter(|name| !name.is_empty())
                    .unwrap_or_else(|| company(&symbol).into()),
                exchange: trade.exchange,
                lots: VecDeque::new(),
            }
        });
        if trade.side == TradeSide::Buy {
            position.lots.push_back(Lot {
                quantity: trade.quantity,
                cost: (trade.quantity * trade.price + trade.fees) / trade.quantity.max(1e-9),
                timestamp_ms: trade.timestamp_ms,
            });
        } else if let Some(event) = realize(trade, symbol, &mut position.lots) {
            if event.is_long_term {
                out.ltcg_gains += event.realized_pnl;
            } else {
                out.stcg_gains += event.realized_pnl;
            }
            out.total_realized_pnl += event.realized_pnl;
            out.realized_events.push(event);
        }
    }
    out.realized_events.reverse();
    out.holdings = symbols
        .into_iter()
        .filter_map(|symbol| {
            let position = positions.remove(&symbol)?;
            holding(symbol, position, prices)
        })
        .collect();
    out.holdings
        .sort_by(|a, b| b.current_value.total_cmp(&a.current_value));
    out.finish()
}

impl PortfolioSummary {
    fn finish(mut self) -> Self {
        self.total_invested = self.holdings.iter().map(|h| h.invested).sum();
        self.total_current_value = self.holdings.iter().map(|h| h.current_value).sum();
        self.total_unrealized_pnl = self.total_current_value - self.total_invested;
        if self.total_invested > 0.0 {
            self.total_unrealized_pct = self.total_unrealized_pnl / self.total_invested * 100.0;
        }
        self.net_total_pnl =
            self.total_unrealized_pnl + self.total_realized_pnl + self.total_dividends;
        self.estimated_tax =
            self.stcg_gains.max(0.0) * 0.20 + (self.ltcg_gains - 125_000.0).max(0.0) * 0.125;
        self
    }
}
