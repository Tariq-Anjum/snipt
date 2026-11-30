import type { ExtractedOtp, SenderKind } from './types';

const OTP_AFTER_KW =
  /\b(?:otp|one[- ]?time[- ]?(?:password|passcode|pin|code)|verification[- ]?code|security[- ]?code|auth(?:entication)?[- ]?code|login[- ]?code|(?:login|verification|security)[- ]?pin|passcode|mpin)\b[^0-9]{0,24}\b([0-9]{4,8})\b/i;

const OTP_BEFORE_KW =
  /\b([0-9]{4,8})\b\s+(?:is|as)\s+(?:(?:your|the)\s+)?(?:[a-z0-9]+\s+){0,4}(?:otp|one[- ]?time|verification|security|login|secret|passcode|code)\b/i;

const OTP_FOR_ACTION = /\botp\)?\s+for\b.{1,80}?\bis\s+([0-9]{4,8})\b/i;

const OTP_PREFIXED = /\bG-([0-9]{6})\b/i;

// "Use 482913 to log in to your account": the code comes first and the purpose follows.
const OTP_USE_CODE =
  /\b(?:use|enter)\s+(?:[0-9]+[- ]digit\s+)?(?:(?:otp|code|pin)\s+)?([0-9]{4,8})\s+(?:to|as|for)\b.{0,40}?\b(?:log ?in|sign ?in|verify|confirm|authenticate|register|activate|otp|code)\b/i;

// "Please share 4821 OTP with our delivery partner" / "SHARE THIS CODE AFTER CHECKING THE ITEMS : 5532": delivery handover codes.
const OTP_SHARE_CODE = /\bshare\s+([0-9]{4,8})\s+(?:otp|code)\b/i;
const OTP_SHARE_THIS = /\bshare\s+this\s+(?:otp|code)\b[^0-9]{0,100}?\b([0-9]{4,8})\b/i;

// "Your Uber code is 3391": a bare "code" is only an OTP when the message warns against sharing it.
const OTP_CODE_IS = /\bcode\s+(?:is|:)\s*([0-9]{4,8})\b/i;
const SHARE_WARNING = /\b(?:do\s+not|don'?t|never)\s+(?:share|disclose|tell)\b/i;

const FALSE_POSITIVE_PREFIX = /(?:rs\.?|inr|₹|a\/c|acct|xx+|ending)\s*$/i;

export function extractOtp(body: string, senderKind: SenderKind): ExtractedOtp | null {
  const regexes = [OTP_PREFIXED, OTP_BEFORE_KW, OTP_FOR_ACTION, OTP_AFTER_KW, OTP_USE_CODE, OTP_SHARE_CODE, OTP_SHARE_THIS,
    ...SHARE_WARNING.test(body) ? [OTP_CODE_IS] : []];

  for (const re of regexes) {
    const match = re.exec(body);
    if (!match || !match[1]) continue;

    const code = match[1];
    const matchIndex = match.index + match[0].indexOf(code);
    const prefixStart = Math.max(0, matchIndex - 12);
    const prefix = body.slice(prefixStart, matchIndex);

    if (FALSE_POSITIVE_PREFIX.test(prefix)) {
      continue;
    }

    if (code.length === 4) {
      const num = Number.parseInt(code, 10);
      if (num >= 2020 && num <= 2035 && !body.toLowerCase().includes('otp')) {
        continue;
      }
    }

    let serviceHint: string | null = null;
    if (senderKind.type === 'DltHeader') {
      serviceHint = senderKind.entity;
    } else if (senderKind.type === 'Alphanumeric') {
      serviceHint = senderKind.value;
    }

    return {
      code,
      serviceHint,
      ttlSeconds: 86_400,
    };
  }

  return null;
}
