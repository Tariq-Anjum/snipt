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
    r"\b(?:NSECM|BSECM|traded\s+value|sip\s+purchase|demat|contract\s+note|trade\s+(?:executed|confirmation)|order\s+to\s+(?:buy|sell)|(?:buy|sell)\s+order|cdsl|nsdl|[A-Z0-9&]+-EQ|dividend|mutual\s+fund|folio\s+(?:no|number)|(?:sip|ipo)\s+(?:order|application|allotment|instalment|installment|registration|investment|debit|unit)|(?:cas|consolidated account statement)\s+(?:statement|is ready|sent|for)|(?:shares|units)\s+(?:allotted|credited|redeemed)|(?:shares|qty)\s+of\s+[A-Z0-9&-]+\s+(?:on\s+(?:nse|bse)|@))\b",
    i
);
js_regex!(
    trade_confirmed,
    r"\b(?:NSECM|BSECM|traded\s+value|contract\s+note|trade\s+(?:executed|confirmation)|(?:bought|sold|purchased)\s+[0-9][0-9,.]*\s*(?:shares|units|qty)|(?:order|trade)\b.{0,60}\b(?:executed|filled|traded)|(?:shares|units)\s+(?:allotted|credited|redeemed|debited)|allotted|dividend\b.{0,60}\b(?:credited|paid)|(?:credit|debit)\s+in\s+a\/c|(?:demat|dp)\b.{0,40}\b(?:credited|debited)|redemption\b.{0,60}\b(?:processed|successful|accepted)|(?:sip|ipo)\b.{0,50}\b(?:processed|successful|submitted|allotted|debited))\b",
    i
);
js_regex!(
    banking,
    r"\b(?:upi|vpa|neft|imps|rtgs|atm|bank\s+account|(?:credit|debit)\s*card|card\s+(?:(?:no|ending|statement|bill)\b|[x*]+[0-9])|balance\s+(?:is|in|as\s+of|below)|(?:avl|available)\.?\s*(?:bal|lmt|limit)\b|(?:a\/c|acct?|account|wallet)\s*(?:no\.?\s*)?(?:[x*.]+[0-9]|ending\b)|(?:loan\s+)?emi\s+(?:of|due|paid|overdue|debited)|salary\s+credited|(?:e-?)?mandate|autopay|autodebit|nach|ecs|(?:transaction|payment)\s+(?:failed|declined|reversed))\b",
    i
);
js_regex!(
    bank_event,
    r"\b(?:debit(?:ed)?|credit(?:ed)?|balance|withdraw(?:al|n)|deposit(?:ed)?|refund(?:ed)?|declined|failed|reversal|loan|statement|limit|fraud|kyc|cheque)\b",
    i
);
js_regex!(
    loyalty,
    r"\b(?:(?:points|super\s*coins?|neu\s*coins?|power\s+cash|bonus\s+cash|cashback)\b.{0,50}\b(?:credited|earned|redeemed|adjusted|expir(?:e|es|ed|y|ing)|balance)|(?:earned|redeemed|credited)\b.{0,40}\b(?:points|super\s*coins?|neu\s*coins?|cashback)|(?:vouchers?|coupons?|rewards?)\b.{0,40}\b(?:issued|added|earned|ready to use|remaining|left|expir(?:e|es|ed|y|ing))|(?:upgraded|promoted)\s+to\s+(?:[a-z]+\s+){0,2}(?:tier|status|member)|(?:your|you have)\b.{0,30}\b(?:points|super\s*coins?)\b.{0,20}\b(?:left|remaining|available))\b",
    i
);
js_regex!(
    loyalty_confirmed,
    r"\b(?:(?:points|super\s*coins?|neu\s*coins?|power\s+cash|bonus\s+cash|cashback)\b.{0,50}\b(?:credited|earned)|(?:earned|credited)\b.{0,40}\b(?:points|super\s*coins?|neu\s*coins?|cashback)|(?:vouchers?|coupons?)\b.{0,40}\b(?:issued|added)\s+to\s+(?:you|your)|\byour\b[^.]{0,25}\b(?:vouchers?|coupons?)\b[^.]{0,40}\b(?:issued|added))\b",
    i
);
js_regex!(
    promo,
    r"\b(?:earn\s+(?:up\s*to|\d+\s+(?:reward\s+)?points?)|up\s*to\s+\d+\s*%|shop\s+now|apply\s+now|pre[- ]approved|eligible\s+for|special\s+offer|limited[- ]time|limited\s+period|(?:flat|extra|get)\s+\d+\s*%|sale\s+(?:is\s+)?(?:live|starts)|exclusive\s+(?:deal|offer)|(?:win|claim)\s+(?:a\s+)?(?:prize|reward)|(?:click|tap)\s+to\s+(?:claim|apply)|refer\s+and\s+earn|get\s+(?:rs\.?|inr|₹)\s*[0-9][0-9,]*\s*(?:cash\s*back|off)|cashback\s+up\s*to|use\s+code|(?:t\s*&\s*cs?|terms\s*(?:and|&)\s*conditions)\s+apply|open\s+(?:a|an|your|new)?\s*(?:[a-z]+\s+){0,3}account|know\s+more|recharge\s+now|click|download\s+(?:the\s+)?(?:[a-z]+\s+)?app|order\s+now|(?:book|claim)\s+(?:a\s+)?free|earn\s+(?:rs\.?|inr|₹)\s*[0-9][0-9,]*\s*(?:daily|per\s+day|weekly|monthly|every\s+day)|work\s+from\s+home|join\s+(?:our|my|the)\s+(?:whatsapp|telegram)|whatsapp\s+group|wa\.me|t\.me)\b",
    i
);
js_regex!(
    service_confirmed,
    r"\b(?:order\s+(?:#?[A-Z0-9-]*\d[A-Z0-9-]*|id|no\.?|placed|confirmed|shipped|dispatched|cancelled|delivered|ready)|(?:your|the)\s+(?:[a-z]+\s+){0,3}order\s+(?:from|for|of|with|at|is|has|was|will|placed|confirmed|shipped|dispatched|cancelled|delivered|ready|out)|(?:has|have)\s+been\s+(?:shipped|dispatched|delivered|packed|booked|confirmed|cancelled)|(?:is|was|were|will\s+be)\s+(?:shipped|dispatched|delivered|booked|confirmed|cancelled)|^delivered\b|delivery\s+(?:scheduled|attempted|failed|partner)|attempted\s+delivery|re-?attempt|out\s+for\s+delivery|shipment|awb|tracking\s+(?:id|number)|booking\s+(?:id|is|has|confirmed|cancelled)|(?:ticket|pnr|reservation)\s+(?:#?[A-Z0-9-]*\d[A-Z0-9-]*\s+)?(?:confirmed|cancelled)|(?:ticket|pnr|reservation)\s+#?[A-Z0-9-]*\d[A-Z0-9-]*|appointment\b.{0,40}\b(?:confirmed|scheduled|booked)|(?:ride|trip|journey)\b.{0,30}\b(?:completed|booked|confirmed|cancelled|ended)|payment\s+(?:received|successful|confirmed)|recharge\s+(?:of|successful)|service\s+(?:request|appointment)|plan\s+(?:validity|expires)|validity\s+(?:expires|ends)|recharge\s+(?:expires|due)|to\s+resolve\b.{0,40}\bissue|(?:update|status)\s+(?:on|of|for)\s+your\s+(?:request|ticket|complaint|order|booking)|(?:ticket|request|complaint)\s*(?:no\.?|number|id|#)?\s*[:#.-]?\s*[A-Z0-9_-]*\d[A-Z0-9_-]*\s+(?:is|has\s+been|was)\s+(?:resolved|closed|registered|raised|updated)|complaint\b.{0,40}\b(?:registered|number|resolved|closed)|(?:request|ticket)\s*(?:no\.?|number|id)\s*[:#.-]?\s*[A-Z0-9_-]*\d|service\s+(?:update|partner|engineer|technician|visit)|authori[sz]ed\s+service|recharge\s+plan\s+(?:has\s+)?expired|plan\b.{0,60}\bis\s+now\s+active|plan\s+(?:has\s+)?expired|subject\s+to\s+realis?zation|payment\s+against\b.{0,80}\breceived|order\s+for\s+cons(?:umer)?\s+no|expected\s+delivery|delivered\s+your\b.{0,40}\border|order\s*:\s*[0-9]{6,}|return\s*(?:no\.?|number|id)\s*[:#]?\s*[A-Z0-9_-]*\d|return\b.{0,60}\b(?:is|has\s+been)\s+(?:approved|initiated|picked\s+up|processed|scheduled))\b",
    i
);
js_regex!(
    service,
    r"\b(?:(?:electricity|water|gas|broadband|mobile|utility|postpaid)\s+(?:bill|payment|plan)|subscription\s+(?:of|renews|expires|cancelled|renewed|[0-9]+\s+(?:is\s+)?activated)|autorenew|(?:insurance\s+)?premium\b.{0,50}\b(?:due|renewal)|dth\s+(?:top[- ]?up|recharge)|(?:bill|invoice)\s+(?:no|due|generated|for|paid)|bill\b.{0,50}\b(?:generated|due|overdue)|(?:report|results?)\s+(?:is|are)\s+(?:now\s+)?ready|ready\s+for\s+(?:pickup|collection)|data\s+(?:quota|pack|balance)|refund\s+(?:initiated|processed))\b",
    i
);
// Money or finance information that outranks promotional wording: a wallet top-up, government contribution or passbook balance,
// a payee added to the bank account, a card about to expire.
js_regex!(
    finance_info,
    r"\b(?:(?:rs\.?|inr|₹)\s*[0-9][0-9,.]*\s+(?:has\s+been\s+)?added\s+to\s+(?:your\s+)?(?:[a-z]+\s+){0,3}(?:money|wallet)|passbook\s+balance|contributions?\s+of\s+(?:rs\.?|inr|₹)|contributions?\s+against\s+[0-9]+\s+days|payee\b.{0,40}?\badded|transfer\s+funds\s+after\s+[0-9]+\s+min|card\b.{0,25}\bwill\s+expire|card\s+(?:renewal|replacement))\b",
    i
);
// "Thanks for shopping at X! ... your bill / feedback" is a purchase receipt unless it carries an offer.
js_regex!(
    post_purchase,
    r"\b(?:thanks?\s+for\s+shopping\s+(?:at|with)|(?:see|view|download|get)\s+your\s+(?:e-?)?(?:bill|invoice|receipt))\b",
    i
);
js_regex!(
    offer_words,
    r"\b(?:[0-9]+\s*%|coupon|voucher|discount|use\s+code|next\s+(?:purchase|order|visit)|sale|offers?|cashback|win)\b",
    i
);
// A welcome coupon for a first order is marketing, even though it says "order".
js_regex!(
    welcome_offer,
    r"\b(?:welcome\s+(?:coupon|offer|bonus|voucher|gift)|avail\s+(?:your|the|this)\s+(?:[a-z]+\s+){0,2}(?:coupon|offer|voucher|discount)|(?:coupon|voucher|discount)\s+of\s+(?:rs\.?|inr|₹)\s*[0-9][0-9,]*\s+on\s+your\s+first)\b",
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
js_regex!(
    movement_amount,
    r"\b(?:debited|credited|spent|received|withdrawn|transferred|paid|sent)\b.{0,60}(?:\brs\.?|\binr\b|₹)\s*[0-9]|(?:\brs\.?|\binr\b|₹)\s*[0-9][0-9,.]*.{0,40}\b(?:debited|credited|spent|received|withdrawn|transferred|paid|sent)\b",
    i
);
js_regex!(
    failed_payment,
    r"\b(?:(?:transaction|txn|payment|purchase)\b.{0,65}\b(?:failed|declined|unsuccessful)|(?:failed|declined|unsuccessful)\s+(?:transaction|txn|payment|purchase))\b",
    i
);
js_regex!(
    refund_reversal,
    r"\b(?:refund(?:ed)?|reversed|reversal)\b",
    i
);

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
    let movement = account_movement().is_match(body);
    // Cashback, points or vouchers credited belong to Loyalty unless they refund or reverse a payment.
    let banking = (!loyalty || refund_reversal().is_match(body))
        && (finance_info().is_match(body)
            || if promotional {
                movement || failed_payment().is_match(body) || movement_amount().is_match(body)
            } else {
                movement
                    || banking().is_match(body)
                    || (!loyalty && finance_parsed.is_some() && posted_entry().is_match(body))
                    || (crate::accounts::bank_for_entity(entity).is_some()
                        && (bank_event().is_match(body) || finance_parsed.is_some()))
            });
    let welcome_offer = welcome_offer().is_match(body);
    let service_confirmed = !welcome_offer
        && (service_confirmed().is_match(body)
            || (post_purchase().is_match(body) && !offer_words().is_match(body)));
    let service = !welcome_offer
        && (service_confirmed
            || service().is_match(body)
            || (classification.reason == ClassificationReason::ServiceRule
                && classification.category == Category::Priority));
    if *sender_kind == SenderKind::PhoneNumber
        && !(promotional || trading || banking || loyalty || service)
        && classification.category != Category::Spam
    {
        Personal
    } else if trading && (!promotional || trade_confirmed().is_match(body)) {
        Trading
    } else if banking {
        Banking
    } else if loyalty && (!promotional || loyalty_confirmed().is_match(body)) {
        Loyalty
    } else if service && (!promotional || service_confirmed) {
        Transactions
    } else {
        Promotion
    }
}
