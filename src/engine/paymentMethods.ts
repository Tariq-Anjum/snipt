import { accountBank, canonicalAccountDigits } from './accounts';
import { detectPaymentMethod, extractAccountDigits } from './finance';
import { inboxTab } from './inboxTab';
import { extractReminder } from './reminder';
import type { ParsedSms } from './types';

export type AccountKind = 'account' | 'creditCard' | 'debitCard' | 'wallet';
export interface PaymentMethodOverride {
  statementDay?: number | null;
  dueDay?: number | null;
  availableCreditLimit?: number | null;
  totalCreditLimit?: number | null;
}

export interface PaymentMethodDetails {
  id: string;
  bank: string;
  lastDigits: string | null;
  kind: AccountKind;
  statementDay: number | null;
  dueDay: number | null;
  latestBalance: number | null;
  balanceUpdatedAtMs: number | null;
  availableCreditLimit: number | null;
  totalCreditLimit: number | null;
}

const AVAIL_LIMIT = /\b(?:(?:avl|avbl|avail(?:able)?)\.?\s*(?:(?:credit|cr)\.?\s*)?(?:lmt|limit))\s*(?:is|:|of)?\s*(?:rs\.?|inr|₹)\s*[:.,]?\s*(-?[0-9][0-9,]*(?:\.[0-9]{1,2})?)/i;
const TOTAL_LIMIT = /\b(?:total\s+(?:(?:credit|cr)\.?\s*)?(?:lmt|limit)\s*(?:is|:|of)?|credit\s+(?:limit|lmt)\s+(?:has been changed to|is now|increased to|revised to))\s*(?:rs\.?|inr|₹)\s*[:.,]?\s*([0-9][0-9,]*(?:\.[0-9]{1,2})?)/i;
const ACCOUNT_BALANCE = /\b(?:(?:(?:avl|avbl|clr|avail(?:able)?)\.?\s*)?bal(?:ance)?)\s*(?:(?:in|of)\s+.{1,50}?)?(?:is|:|-)?\s*(?:rs\.?|inr|₹)\s*[:.,]?\s*(-?[0-9][0-9,]*(?:\.[0-9]{1,2})?)/i;
const OUTSTANDING = /\b(?:current\s+outstanding|curr\.?\s+o\/s|outstanding\s+balance)\s*(?:is|:)?\s*(?:rs\.?|inr|₹)\s*[:.,]?\s*(-?[0-9][0-9,]*(?:\.[0-9]{1,2})?)/i;
const STATEMENT_DAY = /\b(?:stmt|statement)\s+(?:date(?:d)?\s*[:.-]?\s*|as\s+of\s+|on\s+)([0-9]{1,2})[-/. ](?:jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec|0?[1-9]|1[0-2])\b/i;
const DUE_DAY = /\b(?:due\s*(?:date|on|by)?|pay(?:able)?\s+by)\s*(?:is|:)?\s*([0-9]{1,2})[-/. ](?:jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec|0?[1-9]|1[0-2])\b/i;
const CARD_STATEMENT = /\b(?:statement|stmt|credit\s*card\s+bill)\b/i;
const DEBIT_CARD = /\bdebit\s*card\b/i;
const WALLET = /\b(?:wallet|fastag|zomato\s+money)\b/i;

function value(pattern: RegExp, body: string): number | null {
  const raw = pattern.exec(body)?.[1];
  const n = raw === undefined ? NaN : Number(raw.replaceAll(',', ''));
  return Number.isFinite(n) ? n : null;
}

function day(pattern: RegExp, body: string): number | null {
  const n = value(pattern, body);
  return n !== null && n >= 1 && n <= 31 ? n : null;
}

/** Due day from a bill reminder ("due by 15 June", "Amount Due ... by 05-Oct-26"). */
function reminderDueDay(body: string): number | null {
  const r = extractReminder(body);
  const n = r?.kind === 'BillDue' && r.dateText ? Number.parseInt(r.dateText, 10) : NaN;
  return n >= 1 && n <= 31 ? n : null;
}

function accountKind(body: string, p: ParsedSms): AccountKind {
  if (DEBIT_CARD.test(body)) return 'debitCard';
  if ((p.transaction?.paymentMethod ?? detectPaymentMethod(body, null)) === 'Credit Card' ||
      AVAIL_LIMIT.test(body) || TOTAL_LIMIT.test(body)) return 'creditCard';
  return WALLET.test(body) ? 'wallet' : 'account';
}

export function paymentMethods(
  messages: ParsedSms[],
  overrides: Record<string, PaymentMethodOverride> = {},
): PaymentMethodDetails[] {
  const groups = new Map<string, { bank: string; kind: AccountKind; digits: Set<string>;
    alerts: { body: string; ts: number; digits: string | null; balance: number | null }[] }>();
  for (const p of messages) {
    const { sms, senderKind, classification, transaction } = p;
    if (sms.isOutgoing || inboxTab({ ...sms, senderKind, classification, financeParsed: transaction,
      isSavedContact: sms.isKnownContact, hasOtp: p.otp !== null }) !== 'Banking') continue;
    const bank = accountBank(sms.sender);
    const kind = accountKind(sms.body, p);
    const digits = transaction?.accountLast4 ?? extractAccountDigits(sms.body);
    const balance = value(ACCOUNT_BALANCE, sms.body) ??
      (kind === 'creditCard' || kind === 'debitCard' ? null : transaction?.availableBalance ?? null);
    const hasCardDetails = kind === 'creditCard' &&
      (CARD_STATEMENT.test(sms.body) || AVAIL_LIMIT.test(sms.body) || TOTAL_LIMIT.test(sms.body));
    if (!digits && balance === null && kind !== 'wallet' && !hasCardDetails) continue;
    const key = JSON.stringify([bank, kind]);
    const group = groups.get(key) ?? { bank, kind, digits: new Set(), alerts: [] };
    if (digits) group.digits.add(digits);
    group.alerts.push({ body: sms.body, ts: sms.timestampMs, digits, balance });
    groups.set(key, group);
  }

  const methods = new Map<string, PaymentMethodDetails>();
  for (const { bank, kind, digits, alerts } of groups.values()) {
    for (const alert of alerts.sort((a, b) => a.ts - b.ts)) {
      const lastDigits = canonicalAccountDigits(alert.digits, digits);
      if (!lastDigits && digits.size) continue;
      const id = JSON.stringify([bank, kind, lastDigits]);
      const method = methods.get(id) ?? {
        id, bank, kind, lastDigits, statementDay: null, dueDay: null,
        latestBalance: null, balanceUpdatedAtMs: null, availableCreditLimit: null, totalCreditLimit: null,
      };
      const { body } = alert;
      if (kind === 'creditCard') {
        if (CARD_STATEMENT.test(body)) method.statementDay = day(STATEMENT_DAY, body) ?? method.statementDay;
        method.dueDay = day(DUE_DAY, body) ?? reminderDueDay(body) ?? method.dueDay;
        const available = value(AVAIL_LIMIT, body);
        const outstanding = value(OUTSTANDING, body);
        const total = value(TOTAL_LIMIT, body) ??
          (available !== null && outstanding !== null && Number.isFinite(available + outstanding) && available + outstanding >= 0 ? available + outstanding : null);
        method.availableCreditLimit = available ?? method.availableCreditLimit;
        method.totalCreditLimit = total ?? method.totalCreditLimit;
      } else if (alert.balance !== null) {
        method.latestBalance = alert.balance;
        method.balanceUpdatedAtMs = alert.ts;
      }
      methods.set(id, method);
    }
  }
  return [...methods.values()].map(method => {
    const shortId = method.lastDigits?.length === 4
      ? JSON.stringify([method.bank, method.kind, method.lastDigits.slice(-3)]) : method.id;
    const peers = [...methods.values()].filter(other => other.bank === method.bank && other.kind === method.kind &&
      other.lastDigits?.length === 4 && other.lastDigits.endsWith(method.lastDigits?.slice(-3) ?? ''));
    const override = overrides[method.id] ?? (peers.length === 1 ? overrides[shortId] : undefined);
    if (!override || method.kind !== 'creditCard') return method;
    return {
      ...method,
      statementDay: override.statementDay ?? method.statementDay,
      dueDay: override.dueDay ?? method.dueDay,
      availableCreditLimit: override.availableCreditLimit ?? method.availableCreditLimit,
      totalCreditLimit: override.totalCreditLimit ?? method.totalCreditLimit,
    };
  }).sort((a, b) => a.id < b.id ? -1 : a.id > b.id ? 1 : 0);
}
