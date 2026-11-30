use crate::jsre::js_regex;
use sms_types::{
    Category, Classification, ClassificationReason, DltSuffix, ExtractedTransaction, InboxTab,
    SenderKind,
};

js_regex!(
    trading_sender,
    r"^(?:ZERODHA|ZERDHA|ZRODHA|FIVEPS|ANGBRK|ALICEB|GEOJIT|HDFCSC|ISECLD|AXISDT|NSESMS|BSELTD|TATAMF|ABSLMF|BSLAMC|IPRUMF|LNTAMC|SBIMFD|FTALRT|GROWW|UPSTOX|ANGEL|ANGONE|CDSL|NSDL|NSE|NSETRA|BSE|BSEIND|BSEST|KFIN|KFINTE|CAMS|CAMSMF|MFCTRL|MFUTIL|SBIMF|HDFCMF|ICICIMF|UTIMF|AXISMF|NIPPONMF|KOTAKMF)$",
    i
);
js_regex!(
    trading,
    r"\b(?:NSECM|BSECM|traded\s+value|sip\s+purchase|demat|contract\s+note|trade\s+(?:executed|confirmation)|dividend|mutual\s+fund|folio\s+(?:no|number)|(?:sip|ipo)\s+(?:order|application|allotment|instalment|installment|registration|investment|debit|unit)|(?:cas|consolidated account statement)\s+(?:statement|is ready|sent|for)|(?:shares|units)\s+(?:allotted|credited|redeemed)|(?:shares|qty)\s+of\s+[A-Z0-9&-]+\s+(?:on\s+(?:nse|bse)|@))\b",
    i
);
js_regex!(
    banking,
    r"\b(?:upi|vpa|neft|imps|rtgs|atm|bank\s+account|(?:credit|debit)\s*card|card\s+(?:no|ending|xx|statement|bill)|balance\s+(?:is|in|as\s+of|below)|(?:avl|available)\.?\s*(?:bal|lmt|limit)\b|(?:a\/c|acct?|account|wallet)\s*(?:no\.?\s*)?(?:[x*.]+[0-9]|ending\b)|(?:loan\s+)?emi\s+(?:of|due|paid|overdue|debited)|salary\s+credited|(?:e-?)?mandate|autopay|autodebit|nach|ecs|(?:transaction|payment)\s+(?:failed|declined|reversed))\b",
    i
);
js_regex!(
    bank_event,
    r"\b(?:debit(?:ed)?|credit(?:ed)?|balance|withdraw(?:al|n)|deposit(?:ed)?|refund(?:ed)?|declined|failed|reversal|loan|statement|limit|fraud|kyc|cheque)\b",
    i
);
js_regex!(
    loyalty,
    r"\b(?:(?:points|super\s*coins?|neu\s*coins?|power\s+cash|bonus\s+cash|cashback)\b.{0,50}\b(?:credited|earned|redeemed|adjusted|expir(?:y|es|ing)|balance)|(?:earned|redeemed|credited)\b.{0,40}\b(?:points|super\s*coins?|neu\s*coins?|cashback)|(?:voucher|coupon|reward)\b.{0,40}\b(?:issued|added|earned|ready to use)|(?:your|you have)\b.{0,30}\b(?:points|super\s*coins?)\b.{0,20}\b(?:left|remaining|available))\b",
    i
);
js_regex!(
    promo,
    r"\b(?:earn\s+(?:up\s*to|\d+\s+(?:reward\s+)?points?)|up\s*to\s+\d+\s*%|shop\s+now|apply\s+now|pre[- ]approved|eligible\s+for|special\s+offer|limited[- ]time|(?:flat|extra|get)\s+\d+\s*%|sale\s+(?:is\s+)?(?:live|starts)|exclusive\s+(?:deal|offer)|(?:win|claim)\s+(?:a\s+)?(?:prize|reward)|(?:click|tap)\s+to\s+(?:claim|apply)|refer\s+and\s+earn)\b",
    i
);
js_regex!(
    service,
    r"\b(?:order\s+(?:#?\d|id|placed|confirmed|shipped|cancelled|delivered|ready)|(?:your|the)\s+order|delivery\s+(?:scheduled|attempted|failed)|out\s+for\s+delivery|shipment|tracking\s+(?:id|number)|booking\s+(?:id|confirmed|cancelled)|(?:ticket|pnr|reservation)\s+(?:#?[A-Z0-9]*\d[A-Z0-9]*\s+)?(?:confirmed|cancelled)|(?:ticket|pnr|reservation)\s+#?\d|recharge\s+(?:of|successful|expires|due)|(?:electricity|water|gas|broadband|mobile|utility|postpaid)\s+(?:bill|payment|plan)|subscription\s+(?:of|renews|expires|cancelled|renewed|[0-9]+\s+(?:is\s+)?activated)|autorenew|(?:insurance\s+)?premium\b.{0,50}\b(?:due|renewal)|dth\s+(?:top[- ]?up|recharge)|(?:bill|invoice)\s+(?:no|due|generated|for|paid)|payment\s+(?:received|successful|confirmed)|appointment\s+(?:is\s+)?(?:confirmed|scheduled|booked)|(?:report|results?)\s+(?:is|are)\s+(?:now\s+)?ready|ready\s+for\s+(?:pickup|collection)|service\s+(?:request|appointment)|plan\s+(?:validity|expires)|data\s+(?:quota|pack|balance)|refund\s+(?:initiated|processed))\b",
    i
);
js_regex!(
    posted_entry,
    r"\b(?:debited|credited|withdrawn|deposited)\b",
    i
);
js_regex!(
    account_movement,
    r"\b(?:credited|debited|refunded|reversed)\b.{0,40}\b(?:a\/c|account|wallet|card)\b|\b(?:a\/c|account|wallet|card)\b.{0,40}\b(?:credited|debited|refunded|reversed)\b",
    i
);
js_regex!(cashback, r"\bcashback\b", i);

pub struct InboxTabInput<'a> {
    pub sender: &'a str,
    pub sender_kind: &'a SenderKind,
    pub body: &'a str,
    pub classification: &'a Classification,
    pub finance_parsed: Option<&'a ExtractedTransaction>,
    pub is_saved_contact: bool,
    pub has_otp: bool,
}

pub fn inbox_tab(input: InboxTabInput<'_>) -> InboxTab {
    use InboxTab::*;
    let InboxTabInput {
        sender,
        sender_kind,
        body,
        classification,
        finance_parsed,
        is_saved_contact,
        has_otp,
    } = input;
    if has_otp {
        return Otp;
    }
    if is_saved_contact || *sender_kind == SenderKind::Contact {
        return Personal;
    }
    let entity = match sender_kind {
        SenderKind::DltHeader { entity, .. } => entity,
        _ => sms_types::js::trim(sender),
    };
    let loyalty = loyalty().is_match(body);
    let promotional = promo().is_match(body)
        || matches!(
            sender_kind,
            SenderKind::DltHeader {
                suffix: Some(DltSuffix::Promotional),
                ..
            }
        );
    let trading = trading().is_match(body) || trading_sender().is_match(entity);
    let banking = (!loyalty || cashback().is_match(body))
        && (account_movement().is_match(body)
            || (!promotional
                && (banking().is_match(body)
                    || (!loyalty && finance_parsed.is_some() && posted_entry().is_match(body))
                    || (crate::accounts::bank_for_entity(entity).is_some()
                        && (bank_event().is_match(body) || finance_parsed.is_some())))));
    let service = service().is_match(body)
        || (classification.reason == ClassificationReason::ServiceRule
            && classification.category == Category::Priority);
    if *sender_kind == SenderKind::PhoneNumber
        && !(promotional || trading || banking || loyalty || service)
        && classification.category != Category::Spam
    {
        Personal
    } else if trading && !promotional {
        Trading
    } else if banking {
        Banking
    } else if loyalty && !promotional {
        Loyalty
    } else if service && !promotional {
        Transactions
    } else {
        Promotion
    }
}
