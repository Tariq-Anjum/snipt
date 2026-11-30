import { bankForEntity } from './accounts';
import type { Classification, ExtractedTransaction, SenderKind } from './types';

export const INBOX_TABS = ['All', 'OTP', 'Personal', 'Banking', 'Transactions', 'Trading', 'Loyalty', 'Promotion', 'Vault'] as const;
export type InboxTab = typeof INBOX_TABS[number];

const TRADING_SENDER = /^(?:ZERODHA|ZERDHA|ZRODHA|FIVEPS|ANGBRK|ALICEB|GEOJIT|HDFCSC|ISECLD|AXISDT|NSESMS|BSELTD|TATAMF|ABSLMF|BSLAMC|IPRUMF|LNTAMC|SBIMFD|FTALRT|GROWW|UPSTOX|ANGEL|ANGONE|CDSL|NSDL|NSE|NSETRA|BSE|BSEIND|BSEST|KFIN|KFINTE|CAMS|CAMSMF|MFCTRL|MFUTIL|SBIMF|HDFCMF|ICICIMF|UTIMF|AXISMF|NIPPONMF|KOTAKMF)$/i;
const TRADING = /\b(?:NSECM|BSECM|traded\s+value|sip\s+purchase|demat|contract\s+note|trade\s+(?:executed|confirmation)|dividend|mutual\s+fund|folio\s+(?:no|number)|(?:sip|ipo)\s+(?:order|application|allotment|instalment|installment|registration|investment|debit|unit)|(?:cas|consolidated account statement)\s+(?:statement|is ready|sent|for)|(?:shares|units)\s+(?:allotted|credited|redeemed)|(?:shares|qty)\s+of\s+[A-Z0-9&-]+\s+(?:on\s+(?:nse|bse)|@))\b/i;
const BANKING = /\b(?:upi|vpa|neft|imps|rtgs|atm|bank\s+account|(?:credit|debit)\s*card|card\s+(?:no|ending|xx|statement|bill)|balance\s+(?:is|in|as\s+of|below)|(?:avl|available)\.?\s*(?:bal|lmt|limit)\b|(?:a\/c|acct?|account|wallet)\s*(?:no\.?\s*)?(?:[x*.]+[0-9]|ending\b)|(?:loan\s+)?emi\s+(?:of|due|paid|overdue|debited)|salary\s+credited|(?:e-?)?mandate|autopay|autodebit|nach|ecs|(?:transaction|payment)\s+(?:failed|declined|reversed))\b/i;
const BANK_EVENT = /\b(?:debit(?:ed)?|credit(?:ed)?|balance|withdraw(?:al|n)|deposit(?:ed)?|refund(?:ed)?|declined|failed|reversal|loan|statement|limit|fraud|kyc|cheque)\b/i;
const LOYALTY = /\b(?:(?:points|super\s*coins?|neu\s*coins?|power\s+cash|bonus\s+cash|cashback)\b.{0,50}\b(?:credited|earned|redeemed|adjusted|expir(?:y|es|ing)|balance)|(?:earned|redeemed|credited)\b.{0,40}\b(?:points|super\s*coins?|neu\s*coins?|cashback)|(?:voucher|coupon|reward)\b.{0,40}\b(?:issued|added|earned|ready to use)|(?:your|you have)\b.{0,30}\b(?:points|super\s*coins?)\b.{0,20}\b(?:left|remaining|available))\b/i;
const PROMO = /\b(?:earn\s+(?:up\s*to|\d+\s+(?:reward\s+)?points?)|up\s*to\s+\d+\s*%|shop\s+now|apply\s+now|pre[- ]approved|eligible\s+for|special\s+offer|limited[- ]time|(?:flat|extra|get)\s+\d+\s*%|sale\s+(?:is\s+)?(?:live|starts)|exclusive\s+(?:deal|offer)|(?:win|claim)\s+(?:a\s+)?(?:prize|reward)|(?:click|tap)\s+to\s+(?:claim|apply)|refer\s+and\s+earn)\b/i;
const SERVICE = /\b(?:order\s+(?:#?\d|id|placed|confirmed|shipped|cancelled|delivered|ready)|(?:your|the)\s+order|delivery\s+(?:scheduled|attempted|failed)|out\s+for\s+delivery|shipment|tracking\s+(?:id|number)|booking\s+(?:id|confirmed|cancelled)|(?:ticket|pnr|reservation)\s+(?:#?[A-Z0-9]*\d[A-Z0-9]*\s+)?(?:confirmed|cancelled)|(?:ticket|pnr|reservation)\s+#?\d|recharge\s+(?:of|successful|expires|due)|(?:electricity|water|gas|broadband|mobile|utility|postpaid)\s+(?:bill|payment|plan)|subscription\s+(?:of|renews|expires|cancelled|renewed|[0-9]+\s+(?:is\s+)?activated)|autorenew|(?:insurance\s+)?premium\b.{0,50}\b(?:due|renewal)|dth\s+(?:top[- ]?up|recharge)|(?:bill|invoice)\s+(?:no|due|generated|for|paid)|payment\s+(?:received|successful|confirmed)|appointment\s+(?:is\s+)?(?:confirmed|scheduled|booked)|(?:report|results?)\s+(?:is|are)\s+(?:now\s+)?ready|ready\s+for\s+(?:pickup|collection)|service\s+(?:request|appointment)|plan\s+(?:validity|expires)|data\s+(?:quota|pack|balance)|refund\s+(?:initiated|processed))\b/i;
const POSTED_ENTRY = /\b(?:debited|credited|withdrawn|deposited)\b/i;
const ACCOUNT_MOVEMENT = /\b(?:credited|debited|refunded|reversed)\b.{0,40}\b(?:a\/c|account|wallet|card)\b|\b(?:a\/c|account|wallet|card)\b.{0,40}\b(?:credited|debited|refunded|reversed)\b/i;

export function inboxTab(input: {
  sender: string;
  senderKind: SenderKind;
  body: string;
  classification: Classification;
  financeParsed?: ExtractedTransaction | null;
  isSavedContact: boolean;
  hasOtp: boolean;
}): InboxTab {
  const { sender, senderKind, body, classification, financeParsed, isSavedContact, hasOtp } = input;
  if (hasOtp) return 'OTP';
  if (isSavedContact || senderKind.type === 'Contact') return 'Personal';

  const entity = senderKind.type === 'DltHeader' ? senderKind.entity : sender.trim();
  const loyalty = LOYALTY.test(body);
  const promotional = PROMO.test(body) || (senderKind.type === 'DltHeader' && senderKind.suffix === 'Promotional');
  const trading = TRADING.test(body) || TRADING_SENDER.test(entity);
  const banking = (!loyalty || /\bcashback\b/i.test(body)) &&
    (ACCOUNT_MOVEMENT.test(body) || (!promotional &&
      (BANKING.test(body) || (!loyalty && financeParsed != null && POSTED_ENTRY.test(body)) || (bankForEntity(entity) !== undefined && (BANK_EVENT.test(body) || financeParsed != null)))));
  const service = SERVICE.test(body) || classification.reason === 'service_rule' && classification.category === 'Priority';

  if (senderKind.type === 'PhoneNumber' && !promotional && !trading && !banking && !loyalty && !service &&
      classification.category !== 'Spam') return 'Personal';
  if (trading && !promotional) return 'Trading';
  if (banking) return 'Banking';
  if (loyalty && !promotional) return 'Loyalty';
  if (service && !promotional) return 'Transactions';
  return 'Promotion';
}
