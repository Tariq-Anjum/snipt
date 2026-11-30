//! Port of reminder.ts — PNR / bill due / delivery reminders.

use crate::finance::extract_account_digits;
use crate::jsre::js_regex;
use sms_types::{ExtractedReminder, ReminderKind, js};

js_regex!(
    pnr_re,
    r"\bpnr\s*(?:no\.?|number|#|:|-)?\s*([A-Z0-9]{6,10})\b",
    i
);
js_regex!(
    due_date_re,
    r"\b(?:due\s*(?:date|by|on)|pay\s*(?:by|before)|payable\s+by|last\s*date)\s*(?:is|:)?\s*([0-9]{1,2}[-/ ][A-Za-z0-9]{2,9}(?:[-/ ][0-9]{2,4})?)",
    i
);
// "Pay Total Amount Due of Rs 1,000 or Minimum Amount Due Rs 100 by 05-Oct-26": the date follows the amounts.
js_regex!(
    due_amount_by_re,
    r"\bdue\b.{0,80}?\bby\s+([0-9]{1,2}[-/ ][A-Za-z0-9]{2,9}(?:[-/ ][0-9]{2,4})?)",
    i
);
// An unpaid card bill or an autopay notice that states no date.
js_regex!(
    due_no_date_re,
    r"\b(?:(?:total|minimum|min\.?)\s+(?:amount\s+|amt\.?\s+)?due\b|to\s+be\s+debited\b)",
    i
);
js_regex!(
    amount_re,
    r"(?:rs\.?|inr|₹)\s*[:.,]?\s*([0-9][0-9,]*(?:\.[0-9]{1,2})?)",
    i
);
js_regex!(
    delivery_re,
    r"\b(?:out\s+for\s+delivery|arriving\s+today|will\s+be\s+delivered\s+today)\b",
    i
);

fn delivery_reminder(body: &str) -> Option<ExtractedReminder> {
    delivery_re().is_match(body).then(|| ExtractedReminder {
        kind: ReminderKind::Delivery,
        reference: None,
        date_text: Some("Today".into()),
        summary: "Package out for delivery today".into(),
        amount: None,
    })
}

pub fn extract_reminder(body: &str) -> Option<ExtractedReminder> {
    if let Some(c) = pnr_re().captures(body) {
        let pnr = c[1].to_ascii_uppercase();
        return Some(ExtractedReminder {
            kind: ReminderKind::TravelPnr,
            summary: format!("Travel Booking (PNR: {pnr})"),
            reference: Some(pnr),
            date_text: None,
            amount: None,
        });
    }
    let due = due_date_re()
        .captures(body)
        .or_else(|| due_amount_by_re().captures(body));
    let undated = due.is_none() && due_no_date_re().is_match(body);
    if due.is_some() || undated {
        let date_text = due.map(|c| js::trim(&c[1]).to_string());
        let amount = amount_re()
            .captures(body)
            .and_then(|c| c[1].replace(',', "").parse::<f64>().ok())
            .filter(|n| n.is_finite() && *n > 0.0);
        if undated && amount.is_none() {
            return delivery_reminder(body);
        }
        let summary = format!(
            "Bill payment{} due{}",
            amount.map_or(String::new(), |a| format!(" of Rs {a}")),
            date_text
                .as_ref()
                .map_or(String::new(), |d| format!(" on {d}"))
        );
        return Some(ExtractedReminder {
            kind: ReminderKind::BillDue,
            reference: extract_account_digits(body).map(str::to_owned),
            date_text,
            summary,
            amount,
        });
    }
    delivery_reminder(body)
}
