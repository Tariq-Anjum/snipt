//! Port of finance.ts — Indian UPI / credit card / savings transaction extraction.

use crate::jsre::js_regex;
use sms_types::{ExtractedTransaction, PaymentMethod, TxnDirection, TxnKind, js};

js_regex!(
    amount_re,
    r"(?:rs\.?|inr|₹)\s*[:.,]?\s*([0-9][0-9,]*(?:\.[0-9]{1,2})?)",
    i
);
js_regex!(
    failed_re,
    r"\b(?:was not (?:debited|credited|charged)|no amount (?:was )?(?:debited|charged)|(?:transaction|payment|purchase)\b.{0,65}\b(?:failed|declined|unsuccessful))\b",
    i
);
js_regex!(reversal_re, r"\b(?:reversed|refund(?:ed)?)\b", i);

js_regex!(
    account_re,
    r"(?:\b(?:a\/c|ac|acct|account|card)\s*(?:no\.?\s*)?[:#-]?\s*(?:ending\s*(?:with\s*|in\s*)?|[x*.]+)?|\bending\s+(?:with\s+|in\s+)?|\b[xX]+|\*{2,})\s*([0-9]{3,24})\b",
    i
);
// A bare mask ("XX1234", "ending 1234") needs account context: reference numbers, Aadhaar masks and
// "2 x 500" must not become accounts.
js_regex!(
    reference_prefix_re,
    r"\b(?:ref(?:erence)?|utr|txn|trans(?:action)?|aadhaar|aadhar|order|pnr|id|invoice|bill|no)\b\.?\s*[:#-]?\s*(?:[xX]+\s*)*$",
    i
);
js_regex!(year_re, r"^(?:19|20)[0-9]{2}$");
js_regex!(
    account_noun_before_re,
    r"\b(?:a\/c|ac|acct|account|card|loan|wallet)\b[^.]{0,30}$",
    i
);
js_regex!(
    balance_re,
    r"(?:(?:avl|avbl|clr)\.?\s*bal|avail(?:able)?\s*bal(?:ance)?|bal(?:ance)?|(?:total\s+)?credit\s+(?:limit|lmt)|avl\.?\s*lmt|avl\.?\s*limit|avail(?:able)?\s*(?:credit\s*)?(?:limit|lmt))\s*(?:is|:)?\s*(?:rs\.?|inr|₹)\s*[:.,]?\s*(-?[0-9][0-9,]*(?:\.[0-9]{1,2})?)",
    i
);
js_regex!(
    ref_re,
    r"(?:upi\s*(?:ref(?:\s*no)?|id|txn)?|ref(?:\s*no)?|utr)\s*[:#-]?[\s]*([0-9]{10,16}|[a-zA-Z0-9._-]+@[a-zA-Z]{2,})",
    i
);
js_regex!(
    merchant_re,
    r"\b(?:at|to|from|towards|paid\s+to|trf\s+to|vpa)\s+([A-Za-z0-9][A-Za-z0-9 &._@-]{1,32}?)(?:\s+(?:on|via|ref|upi|avl|bal|using|for|at|if)\b|[.,;]|$)",
    i
);
js_regex!(
    merchant_label_re,
    r"\bmerchant\s+([A-Za-z0-9][A-Za-z0-9 &._@-]{1,32}?)(?:\s+(?:on|via|ref|upi|avl|bal|using|for|at|if|as|towards|from|has|is|credit|debit)\b|[.,;]|$)",
    i
);
js_regex!(
    debit_re,
    r"\b(?:debited|spent|paid|sent|withdrawn|deducted|purchase|dr|charged)\b",
    i
);
js_regex!(
    credit_re,
    r"\b(?:credited|received|deposited|refund(?:ed)?|reversed|cashback\s+credited|cr)\b",
    i
);
js_regex!(
    promo_blocker_re,
    r"\b(?:pre-approved|eligible\s+for|get\s+loan|apply\s+now|win\s+upto|flat\s+[0-9]+%\s+off|offer\s+valid|power\s+cash|super\s*coins?|neu\s*coins?|reward\s+points|loyalty\s+points|bonus\s+cash)\b",
    i
);
js_regex!(
    credit_card_re,
    r"\b(?:credit\s*card|cc\s*(?:xx|ending|\d{4})|regalia|millennia|infinia|coral\s*card|amex|sbi\s*card|icici\s*bank\s*card|axis\s*bank\s*card|card\s*(?:no\.?\s*)?(?:xx+|\*+|ending)\s*[0-9]{3,4}|avl\.?\s*lmt|available\s*limit)\b",
    i
);
js_regex!(upi_sent_re, r"\bsent\s+(?:rs\.?|inr|₹)", i);
// Phone round 1 (mirrors finance.ts): non-transactions and balance amounts.
js_regex!(
    due_notice_re,
    r"\b(?:is\s+due|are\s+due|due\s+(?:on|by|date)|amount\s+due|min(?:imum)?\.?\s+(?:amt\.?|amount)\s+due|ignore\s+if\s+(?:already\s+)?paid|bill\s+(?:is\s+)?generated)\b",
    i
);
js_regex!(
    completed_re,
    r"\b(?:debited|credited|spent|withdrawn|deducted|charged)\b",
    i
);
js_regex!(
    future_debit_re,
    r"\b(?:will\s+be|to\s+be)\s+(?:auto-?\s*)?(?:debited|deducted|charged)\b",
    i
);
// A bill that is still unpaid is a reminder, not a credit.
js_regex!(
    unpaid_re,
    r"\bnot\s+(?:yet\s+|been\s+)?received\b|\byet\s+to\s+(?:receive|be\s+received)\b",
    i
);
js_regex!(
    otp_context_re,
    r"\b(?:otp|one[- ]?time|verification\s+code|cvv)\b",
    i
);
// The card issuer confirms a repayment: money into the card account, neither income nor spend.
js_regex!(
    card_payment_re,
    r"\b(?:payment\b.{0,60}?\b(?:(?:has\s+been|is|was)\s+)?received\b.{0,80}?\bcredit\s*card|thank\s+you\s+for\s+(?:the\s+|your\s+)?payment\b.{0,60}?\btowards\b.{0,80}?\bcredit\s*card)",
    i
);
// Debits that carry no "debited/spent": autopay processed, "your transaction of Rs X using ...", wallet balance payment.
js_regex!(
    processed_debit_re,
    r"\b(?:successfully\s+processed\s+(?:the\s+)?payment\s+of\b|your\s+transaction\s+of\s+(?:rs\.?|inr|₹)\s*[0-9][0-9,]*(?:\.[0-9]{1,2})?\s+(?:using|on|at|with)\b|payment\s+of\s+(?:rs\.?|inr|₹)\s*[0-9][0-9,]*(?:\.[0-9]{1,2})?\s+from\s+(?:[a-z]+\s+){0,3}(?:balance|wallet)\s+is\s+successful\b)",
    i
);
js_regex!(
    fastag_re,
    r"\brecharge\s+of\s+(?:rs\.?|inr|₹)\s*[0-9][0-9,]*(?:\.[0-9]{1,2})?\s+for\b.{0,60}?\bfastag\b.{0,80}?\b(?:is\s+)?(?:processed|successful|done)\b",
    i
);
js_regex!(bill_inft_re, r"BIL\*INFT\b", i);
js_regex!(inft_re, r"\bINFT\b", i);
js_regex!(
    biller_receipt_re,
    r"\b(?:payment\b[^\n]{0,100}?\b(?:has\s+been\s+|is\s+)?received|received\s+(?:your\s+)?payment)\b",
    i
);
js_regex!(credited_re, r"\bcredited\b", i);
// Transfer between the user's own accounts: not a transaction. A bank "InfoBIL*INFT*" debit is kept as kind Transfer.
js_regex!(
    own_transfer_re,
    r"\b(?:self\s+transfer|own\s+account\s+transfer)\b",
    i
);
js_regex!(
    foreign_amount_re,
    r"\b(USD|EUR|GBP|AED|SGD)\s*([0-9][0-9,]*(?:\.[0-9]{1,2})?)",
    i
);
js_regex!(
    upi_payee_re,
    r"\bUPI[-:/][0-9]{6,}[-/]([A-Za-z][A-Za-z0-9 &._-]{1,32}?)(?:\.(?:\s|$)|\s+to\s+dispute\b|$)",
    i
);
js_regex!(
    name_credited_re,
    r";\s*([A-Za-z][A-Za-z0-9 &._-]{1,40}?)\s+credited\b",
    i
);
js_regex!(phone_like_re, r"^\+?[0-9][0-9 -]{6,}$");
js_regex!(explicit_debit_card_re, r"\bdebit\s*card\b", i);
js_regex!(explicit_credit_card_re, r"\bcredit\s*card\b", i);
js_regex!(twelve_digits_re, r"^\d{12}$");

/// `Number.parseFloat(raw.replace(/,/g, ''))` + `Number.isFinite` for the
/// digit/comma/decimal strings captured by AMOUNT_RE / BALANCE_RE.
fn parse_inr(raw: &str) -> Option<f64> {
    let cleaned: String = raw.chars().filter(|c| *c != ',').collect();
    cleaned.parse::<f64>().ok().filter(|n| n.is_finite())
}

pub fn detect_payment_method(body: &str, ref_id: Option<&str>) -> PaymentMethod {
    // Credit card charged through UPI is a card spend (card billing cycle).
    if explicit_debit_card_re().is_match(body) {
        return PaymentMethod::SavingsAccount;
    }
    if explicit_credit_card_re().is_match(body) {
        return PaymentMethod::CreditCard;
    }
    let lower = body.to_lowercase();
    let is_upi = lower.contains("upi")
        || lower.contains("vpa")
        || lower.contains("gpay")
        || lower.contains("phonepe")
        || lower.contains("paytm")
        || body.contains('@')
        || (upi_sent_re().is_match(body) && ref_id.is_some_and(|r| twelve_digits_re().is_match(r)));
    if is_upi {
        return PaymentMethod::Upi;
    }
    if credit_card_re().is_match(body) {
        return PaymentMethod::CreditCard;
    }
    PaymentMethod::SavingsAccount
}

/// First INR amount outside a balance / available-limit phrase, or an
/// earlier foreign-currency amount (`currency` = its code).
fn pick_amount(body: &str) -> Option<(f64, String)> {
    let spans: Vec<(usize, usize)> = balance_re()
        .find_iter(body)
        .map(|m| (m.start(), m.end()))
        .collect();
    let mut inr: Option<(f64, usize)> = None;
    for c in amount_re().captures_iter(body) {
        let i = c.get(0).map_or(0, |m| m.start());
        if spans.iter().any(|&(s, e)| i >= s && i < e) {
            continue;
        }
        if let Some(n) = parse_inr(&c[1]).filter(|n| *n > 0.0) {
            inr = Some((n, i));
            break;
        }
    }
    if let Some(f) = foreign_amount_re().captures(body) {
        let fi = f.get(0).map_or(0, |m| m.start());
        if inr.is_none_or(|(_, ii)| fi < ii)
            && let Some(n) = parse_inr(&f[2]).filter(|n| *n > 0.0)
        {
            return Some((n, f[1].to_uppercase()));
        }
    }
    inr.map(|(n, _)| (n, "INR".to_string()))
}

js_regex!(merchant_prefix_re, r"^merchant\s+", i);
js_regex!(dispute_re, r"^dispute\b", i);

fn pick_merchant(body: &str) -> Option<String> {
    if let Some(c) = upi_payee_re()
        .captures(body)
        .or_else(|| name_credited_re().captures(body))
    {
        let p = js::trim(&c[1]).to_string();
        if js::utf16_len(&p) >= 2 {
            return Some(p);
        }
    }
    if let Some(c) = merchant_label_re().captures(body) {
        let label = js::trim(&c[1]);
        if js::utf16_len(label) >= 2 {
            return Some(label.to_string());
        }
    }
    // "to dispute call ..." is bank boilerplate; "to Merchant Netflix" names Netflix.
    merchant_re()
        .captures_iter(body)
        .map(|c| {
            merchant_prefix_re()
                .replace(js::trim(&c[1]), "")
                .into_owned()
        })
        .find(|m| {
            js::utf16_len(m) >= 2 && !phone_like_re().is_match(m) && !dispute_re().is_match(m)
        })
}

pub fn extract_transaction(body: &str) -> Option<ExtractedTransaction> {
    let reversed = reversal_re().is_match(body);
    if failed_re().is_match(body) && !reversed {
        return None;
    }
    if promo_blocker_re().is_match(body) {
        return None;
    }
    if future_debit_re().is_match(body) {
        return None;
    }
    if due_notice_re().is_match(body) && !completed_re().is_match(body) {
        return None;
    }
    if own_transfer_re().is_match(body) || unpaid_re().is_match(body) {
        return None;
    }
    let card_payment = card_payment_re().is_match(body);
    if !card_payment && biller_receipt_re().is_match(body) && !credited_re().is_match(body) {
        return None;
    }
    let fastag = fastag_re().is_match(body);
    let processed = if otp_context_re().is_match(body) {
        None
    } else {
        processed_debit_re().find(body)
    };
    let debit = debit_re().find(body).or(processed);
    let credit = credit_re().find(body);
    if debit.is_none() && credit.is_none() && !fastag && !card_payment {
        return None;
    }
    let (amount, currency) = pick_amount(body)?;

    let direction = match (debit, credit) {
        _ if card_payment => TxnDirection::Credit,
        _ if fastag => TxnDirection::Debit,
        (_, Some(_)) if reversed => TxnDirection::Credit,
        (Some(_), None) => TxnDirection::Debit,
        (None, Some(_)) => TxnDirection::Credit,
        (Some(d), Some(c)) => {
            if d.start() <= c.start() {
                TxnDirection::Debit
            } else {
                TxnDirection::Credit
            }
        }
        (None, None) => TxnDirection::Unknown,
    };

    let account = if fastag {
        None
    } else {
        extract_account_digits(body).map(str::to_owned)
    };
    let balance = if fastag {
        None
    } else {
        balance_re().captures(body).and_then(|c| parse_inr(&c[1]))
    };
    let reference_id = ref_re().captures(body).map(|c| c[1].to_string());
    let merchant_or_vpa = if fastag {
        Some("FASTag".to_string())
    } else if bill_inft_re().is_match(body) {
        Some("Bill payment".to_string())
    } else if card_payment {
        None
    } else {
        pick_merchant(body)
    };

    let payment_method = if card_payment {
        PaymentMethod::CreditCard
    } else {
        detect_payment_method(body, reference_id.as_deref())
    };
    let kind = if card_payment {
        Some(TxnKind::CardPayment)
    } else if fastag || inft_re().is_match(body) {
        Some(TxnKind::Transfer)
    } else {
        None
    };

    Some(ExtractedTransaction {
        amount,
        currency,
        direction,
        payment_method,
        account_last4: account,
        merchant_or_vpa,
        reference_id,
        available_balance: balance,
        is_upi: payment_method == PaymentMethod::Upi,
        kind,
    })
}

pub fn extract_account_digits(body: &str) -> Option<&str> {
    for caps in account_re().captures_iter(body) {
        let whole = caps.get(0)?;
        let digits = caps.get(1)?.as_str();
        // Last 32 characters before the match, like the TypeScript slice.
        let start = body[..whole.start()]
            .char_indices()
            .rev()
            .nth(31)
            .map_or(0, |(i, _)| i);
        let prefix = &body[start..whole.start()];
        let text = whole.as_str();
        let bare_mask = text.starts_with(['x', 'X'])
            && (text.contains(|c: char| js::is_js_whitespace(c))
                || digits.len() > 6
                || reference_prefix_re().is_match(prefix));
        // A bare "ending 2026" is a year ("offer ending 2026"), not a mask, unless an account noun precedes it.
        let bare_ending = text.len() >= 6
            && text.as_bytes()[..6].eq_ignore_ascii_case(b"ending")
            && year_re().is_match(digits)
            && !account_noun_before_re().is_match(prefix);
        if bare_mask || bare_ending {
            continue;
        }
        return Some(&digits[digits.len().saturating_sub(4)..]);
    }
    None
}
