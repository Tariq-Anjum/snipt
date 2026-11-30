//! Port of otp.ts — OTP extraction with currency/card false-positive guard.

use crate::jsre::js_regex;
use sms_types::{ExtractedOtp, SenderKind};

js_regex!(
    otp_after_kw,
    r"\b(?:otp|one[- ]?time[- ]?(?:password|passcode|pin|code)|verification[- ]?code|security[- ]?code|auth(?:entication)?[- ]?code|login[- ]?code|(?:login|verification|security)[- ]?pin|passcode|mpin)\b[^0-9]{0,24}\b([0-9]{4,8})\b",
    i
);
js_regex!(
    otp_before_kw,
    r"\b([0-9]{4,8})\b\s+(?:is|as)\s+(?:(?:your|the)\s+)?(?:[a-z0-9]+\s+){0,4}(?:otp|one[- ]?time|verification|security|login|secret|passcode|code)\b",
    i
);
js_regex!(
    otp_for_action,
    r"\botp\)?\s+for\b.{1,80}?\bis\s+([0-9]{4,8})\b",
    i
);
js_regex!(otp_prefixed, r"\bG-([0-9]{6})\b", i);
// "Use 482913 to log in to your account": the code comes first and the purpose follows.
js_regex!(
    otp_use_code,
    r"\b(?:use|enter)\s+(?:[0-9]+[- ]digit\s+)?(?:(?:otp|code|pin)\s+)?([0-9]{4,8})\s+(?:to|as|for)\b.{0,40}?\b(?:log ?in|sign ?in|verify|confirm|authenticate|register|activate|otp|code)\b",
    i
);
// Delivery handover codes: "share 4821 OTP with our delivery partner", "SHARE THIS CODE AFTER CHECKING ... : 5532".
js_regex!(
    otp_share_code,
    r"\bshare\s+([0-9]{4,8})\s+(?:otp|code)\b",
    i
);
js_regex!(
    otp_share_this,
    r"\bshare\s+this\s+(?:otp|code)\b[^0-9]{0,100}?\b([0-9]{4,8})\b",
    i
);
// "Your Uber code is 3391": a bare "code" is only an OTP when the message warns against sharing it.
js_regex!(otp_code_is, r"\bcode\s+(?:is|:)\s*([0-9]{4,8})\b", i);
js_regex!(
    share_warning,
    r"\b(?:do\s+not|don'?t|never)\s+(?:share|disclose|tell)\b",
    i
);
js_regex!(
    false_positive_prefix,
    r"(?:rs\.?|inr|₹|a\/c|acct|xx+|ending)\s*$",
    i
);

/// `body.slice(max(0, idx - 12), idx)` where `idx` and `12` are UTF-16 units.
/// A surrogate pair straddling the window start is dropped; JS would keep a
/// lone low surrogate there, which can never take part in the `\s*$`-anchored
/// prefix test, so the outcome is identical.
fn utf16_prefix(body: &str, end: usize) -> &str {
    let mut units = 0;
    let mut start = end;
    for (i, ch) in body[..end].char_indices().rev() {
        units += ch.len_utf16();
        if units > 12 {
            break;
        }
        start = i;
    }
    &body[start..end]
}

pub fn extract_otp(body: &str, sender_kind: &SenderKind) -> Option<ExtractedOtp> {
    let mut regexes = vec![
        otp_prefixed(),
        otp_before_kw(),
        otp_for_action(),
        otp_after_kw(),
        otp_use_code(),
        otp_share_code(),
        otp_share_this(),
    ];
    if share_warning().is_match(body) {
        regexes.push(otp_code_is());
    }
    let mut lower: Option<String> = None;

    for re in regexes {
        let Some(caps) = re.captures(body) else {
            continue;
        };
        let Some(code_m) = caps.get(1).filter(|m| !m.as_str().is_empty()) else {
            continue;
        };
        let code = code_m.as_str();
        let whole = caps.get(0).expect("group 0");
        let match_index = whole.start() + whole.as_str().find(code).unwrap_or(0);
        let prefix = utf16_prefix(body, match_index);

        if false_positive_prefix().is_match(prefix) {
            continue;
        }

        if code.len() == 4 {
            let num: i64 = code.parse().unwrap_or(0);
            let lower = lower.get_or_insert_with(|| body.to_lowercase());
            if (2020..=2035).contains(&num) && !lower.contains("otp") {
                continue;
            }
        }

        let service_hint = match sender_kind {
            SenderKind::DltHeader { entity, .. } => Some(entity.clone()),
            SenderKind::Alphanumeric { value } => Some(value.clone()),
            _ => None,
        };

        return Some(ExtractedOtp {
            code: code.to_string(),
            service_hint,
            ttl_seconds: 86_400,
        });
    }
    None
}

/// Masks every occurrence of `code` in `body` that is not part of a longer
/// ASCII digit run (the extractor only matches whole `\b`-bounded digit runs)
/// with one U+2022 per character. Used wherever a body leaves the core
/// without an explicit reveal (OTP list, previews, notifications).
pub fn redact_otp_code(body: &str, code: &str) -> String {
    if code.is_empty() {
        return body.to_string();
    }
    let mask = "\u{2022}".repeat(code.chars().count());
    let bytes = body.as_bytes();
    let mut out = String::with_capacity(body.len());
    let mut last = 0;
    for (i, _) in body.match_indices(code) {
        if i < last {
            continue;
        }
        let end = i + code.len();
        let digit_before = i > 0 && bytes[i - 1].is_ascii_digit();
        let digit_after = end < bytes.len() && bytes[end].is_ascii_digit();
        if digit_before || digit_after {
            continue;
        }
        out.push_str(&body[last..i]);
        out.push_str(&mask);
        last = end;
    }
    out.push_str(&body[last..]);
    out
}

#[cfg(test)]
mod redact_tests {
    use super::redact_otp_code;

    #[test]
    fn masks_whole_digit_runs_only() {
        assert_eq!(
            redact_otp_code("482913 is your OTP. Ref 14829130, again 482913.", "482913"),
            "\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022} is your OTP. Ref 14829130, again \u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}."
        );
        assert_eq!(
            redact_otp_code("G-392814é", "392814"),
            "G-\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}é"
        );
        assert_eq!(redact_otp_code("no code here", ""), "no code here");
    }
}
