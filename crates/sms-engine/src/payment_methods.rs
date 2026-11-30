use crate::accounts::{account_bank, canonical_account_digits};
use crate::finance::{detect_payment_method, extract_account_digits};
use crate::inbox_tab::{InboxTabInput, inbox_tab};
use crate::jsre::js_regex;
use crate::reminder::extract_reminder;
use regex::Regex;
use sms_types::payment_methods::{AccountKind, PaymentMethodDetails, PaymentMethodOverride};
use sms_types::{InboxTab, ParsedSms, PaymentMethod, ReminderKind};
use std::collections::{BTreeMap, HashSet};

js_regex!(
    avail_limit,
    r"\b(?:(?:avl|avbl|avail(?:able)?)\.?\s*(?:(?:credit|cr)\.?\s*)?(?:lmt|limit))\s*(?:is|:|of)?\s*(?:rs\.?|inr|₹)\s*[:.,]?\s*(-?[0-9][0-9,]*(?:\.[0-9]{1,2})?)",
    i
);
js_regex!(
    total_limit,
    r"\b(?:total\s+(?:(?:credit|cr)\.?\s*)?(?:lmt|limit)\s*(?:is|:|of)?|credit\s+(?:limit|lmt)\s+(?:has been changed to|is now|increased to|revised to))\s*(?:rs\.?|inr|₹)\s*[:.,]?\s*([0-9][0-9,]*(?:\.[0-9]{1,2})?)",
    i
);
js_regex!(
    account_balance,
    r"\b(?:(?:(?:avl|avbl|clr|avail(?:able)?)\.?\s*)?bal(?:ance)?)\s*(?:(?:in|of)\s+.{1,50}?)?(?:is|:|-)?\s*(?:rs\.?|inr|₹)\s*[:.,]?\s*(-?[0-9][0-9,]*(?:\.[0-9]{1,2})?)",
    i
);
js_regex!(
    outstanding,
    r"\b(?:current\s+outstanding|curr\.?\s+o\/s|outstanding\s+balance)\s*(?:is|:)?\s*(?:rs\.?|inr|₹)\s*[:.,]?\s*(-?[0-9][0-9,]*(?:\.[0-9]{1,2})?)",
    i
);
js_regex!(
    statement_day,
    r"\b(?:stmt|statement)\s+(?:date(?:d)?\s*[:.-]?\s*|as\s+of\s+|on\s+)([0-9]{1,2})[-/. ](?:jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec|0?[1-9]|1[0-2])\b",
    i
);
js_regex!(
    due_day,
    r"\b(?:due\s*(?:date|on|by)?|pay(?:able)?\s+by)\s*(?:is|:)?\s*([0-9]{1,2})[-/. ](?:jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec|0?[1-9]|1[0-2])\b",
    i
);
js_regex!(
    card_statement,
    r"\b(?:statement|stmt|credit\s*card\s+bill)\b",
    i
);
js_regex!(debit_card, r"\bdebit\s*card\b", i);
js_regex!(wallet, r"\b(?:wallet|fastag|zomato\s+money)\b", i);

fn value(pattern: &Regex, body: &str) -> Option<f64> {
    pattern.captures(body)?[1]
        .replace(',', "")
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
}

fn day(pattern: &Regex, body: &str) -> Option<u8> {
    pattern.captures(body)?[1]
        .parse::<u8>()
        .ok()
        .filter(|n| (1..=31).contains(n))
}

/// Due day from a bill reminder ("due by 15 June", "Amount Due ... by 05-Oct-26").
fn reminder_due_day(body: &str) -> Option<u8> {
    let reminder = extract_reminder(body).filter(|r| r.kind == ReminderKind::BillDue)?;
    let text = reminder.date_text?;
    let digits: String = text.chars().take_while(char::is_ascii_digit).collect();
    digits.parse::<u8>().ok().filter(|n| (1..=31).contains(n))
}

fn account_kind(body: &str, p: &ParsedSms) -> AccountKind {
    if debit_card().is_match(body) {
        return AccountKind::DebitCard;
    }
    let method = p
        .transaction
        .as_ref()
        .map(|t| t.payment_method)
        .unwrap_or_else(|| detect_payment_method(body, None));
    if method == PaymentMethod::CreditCard
        || avail_limit().is_match(body)
        || total_limit().is_match(body)
    {
        AccountKind::CreditCard
    } else if wallet().is_match(body) {
        AccountKind::Wallet
    } else {
        AccountKind::Account
    }
}

struct Alert<'a> {
    body: &'a str,
    timestamp: i64,
    digits: Option<&'a str>,
    balance: Option<f64>,
}

#[derive(Default)]
struct AccountGroup<'a> {
    digits: HashSet<String>,
    alerts: Vec<Alert<'a>>,
}

fn groups(messages: &[ParsedSms]) -> BTreeMap<(String, AccountKind), AccountGroup<'_>> {
    let mut groups = BTreeMap::<_, AccountGroup<'_>>::new();
    for p in messages {
        let sms = &p.sms;
        if sms.is_outgoing
            || inbox_tab(InboxTabInput {
                sender: &sms.sender,
                sender_kind: &p.sender_kind,
                body: &sms.body,
                classification: &p.classification,
                finance_parsed: p.transaction.as_ref(),
                is_saved_contact: sms.is_known_contact,
                has_otp: p.otp.is_some(),
            }) != InboxTab::Banking
        {
            continue;
        }
        let bank = account_bank(&sms.sender);
        let body = &sms.body;
        let kind = account_kind(body, p);
        let digits = p
            .transaction
            .as_ref()
            .and_then(|t| t.account_last4.as_deref())
            .or_else(|| extract_account_digits(body));
        let balance = value(account_balance(), body).or_else(|| {
            if matches!(kind, AccountKind::CreditCard | AccountKind::DebitCard) {
                None
            } else {
                p.transaction.as_ref()?.available_balance
            }
        });
        let has_card_details = kind == AccountKind::CreditCard
            && (card_statement().is_match(body)
                || avail_limit().is_match(body)
                || total_limit().is_match(body));
        if digits.is_none() && balance.is_none() && kind != AccountKind::Wallet && !has_card_details
        {
            continue;
        }
        let group = groups.entry((bank, kind)).or_default();
        if let Some(digits) = digits {
            group.digits.insert(digits.to_owned());
        }
        group.alerts.push(Alert {
            body,
            timestamp: sms.timestamp_ms,
            digits,
            balance,
        });
    }
    groups
}

fn account_id(bank: &str, kind: AccountKind, digits: Option<&str>) -> String {
    serde_json::to_string(&(bank, kind, digits)).expect("account id serializes")
}

fn apply_alert(method: &mut PaymentMethodDetails, alert: Alert<'_>) {
    let body = alert.body;
    if method.kind == AccountKind::CreditCard {
        if card_statement().is_match(body) {
            method.statement_day = day(statement_day(), body).or(method.statement_day);
        }
        method.due_day = day(due_day(), body)
            .or_else(|| reminder_due_day(body))
            .or(method.due_day);
        let available = value(avail_limit(), body);
        let total = value(total_limit(), body).or_else(|| {
            let sum = available? + value(outstanding(), body)?;
            (sum.is_finite() && sum >= 0.0).then_some(sum)
        });
        method.available_credit_limit = available.or(method.available_credit_limit);
        method.total_credit_limit = total.or(method.total_credit_limit);
    } else if let Some(balance) = alert.balance {
        method.latest_balance = Some(balance);
        method.balance_updated_at_ms = Some(alert.timestamp);
    }
}

pub fn payment_methods(
    messages: &[ParsedSms],
    overrides: &BTreeMap<String, PaymentMethodOverride>,
) -> Vec<PaymentMethodDetails> {
    let mut methods = BTreeMap::new();
    for ((bank, kind), mut group) in groups(messages) {
        group.alerts.sort_by_key(|alert| alert.timestamp);
        for alert in group.alerts {
            let digits = canonical_account_digits(alert.digits, Some(&group.digits));
            if digits.is_none() && !group.digits.is_empty() {
                continue;
            }
            let id = account_id(&bank, kind, digits);
            let method = methods
                .entry(id.clone())
                .or_insert_with(|| PaymentMethodDetails {
                    id,
                    bank: bank.clone(),
                    last_digits: digits.map(str::to_owned),
                    kind,
                    statement_day: None,
                    due_day: None,
                    latest_balance: None,
                    balance_updated_at_ms: None,
                    available_credit_limit: None,
                    total_credit_limit: None,
                });
            apply_alert(method, alert);
            if kind == AccountKind::CreditCard {
                let value = overrides.get(&method.id).or_else(|| {
                    let suffix = digits.filter(|d| d.len() == 4).map(|d| &d[1..])?;
                    let canonical = canonical_account_digits(Some(suffix), Some(&group.digits));
                    (canonical == digits)
                        .then(|| overrides.get(&account_id(&bank, kind, Some(suffix))))
                        .flatten()
                });
                if let Some(value) = value {
                    method.statement_day = value.statement_day.or(method.statement_day);
                    method.due_day = value.due_day.or(method.due_day);
                    method.available_credit_limit = value
                        .available_credit_limit
                        .or(method.available_credit_limit);
                    method.total_credit_limit =
                        value.total_credit_limit.or(method.total_credit_limit);
                }
            }
        }
    }
    methods.into_values().collect()
}
