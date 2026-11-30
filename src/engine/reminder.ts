import { extractAccountDigits } from './finance';
import type { ExtractedReminder } from './types';

const PNR_RE = /\bpnr\s*(?:no\.?|number|#|:|-)?\s*([A-Z0-9]{6,10})\b/i;
const DUE_DATE_RE =
  /\b(?:due\s*(?:date|by|on)|pay\s*(?:by|before)|payable\s+by|last\s*date)\s*(?:is|:)?\s*([0-9]{1,2}[-/ ][A-Za-z0-9]{2,9}(?:[-/ ][0-9]{2,4})?)/i;
// "Pay Total Amount Due of Rs 1,000 or Minimum Amount Due Rs 100 by 05-Oct-26": the date follows the amounts.
const DUE_AMOUNT_BY_RE =
  /\bdue\b.{0,80}?\bby\s+([0-9]{1,2}[-/ ][A-Za-z0-9]{2,9}(?:[-/ ][0-9]{2,4})?)/i;
// An unpaid card bill or an autopay notice that states no date.
const DUE_NO_DATE_RE =
  /\b(?:(?:total|minimum|min\.?)\s+(?:amount\s+|amt\.?\s+)?due\b|to\s+be\s+debited\b)/i;
const AMOUNT_RE = /(?:rs\.?|inr|₹)\s*[:.,]?\s*([0-9][0-9,]*(?:\.[0-9]{1,2})?)/i;
const DELIVERY_RE =
  /\b(?:out\s+for\s+delivery|arriving\s+today|will\s+be\s+delivered\s+today)\b/i;

export function extractReminder(body: string): ExtractedReminder | null {
  const pnrMatch = PNR_RE.exec(body);
  if (pnrMatch) {
    const pnr = pnrMatch[1].toUpperCase();
    return {
      kind: 'TravelPnr',
      reference: pnr,
      dateText: null,
      summary: `Travel Booking (PNR: ${pnr})`,
    };
  }

  const dueMatch = DUE_DATE_RE.exec(body) ?? DUE_AMOUNT_BY_RE.exec(body);
  const undated = !dueMatch && DUE_NO_DATE_RE.test(body);
  if (dueMatch || undated) {
    const dateText = dueMatch ? dueMatch[1].trim() : null;
    const raw = AMOUNT_RE.exec(body)?.[1];
    const amount = raw === undefined ? NaN : Number(raw.replace(/,/g, ''));
    const hasAmount = Number.isFinite(amount) && amount > 0;
    if (undated && !hasAmount) return deliveryReminder(body);
    return {
      kind: 'BillDue',
      reference: extractAccountDigits(body),
      dateText,
      summary: `Bill payment${hasAmount ? ` of Rs ${amount}` : ''} due${dateText ? ` on ${dateText}` : ''}`,
      ...(hasAmount ? { amount } : {}),
    };
  }

  return deliveryReminder(body);
}

function deliveryReminder(body: string): ExtractedReminder | null {
  if (DELIVERY_RE.test(body)) {
    return {
      kind: 'Delivery',
      reference: null,
      dateText: 'Today',
      summary: 'Package out for delivery today',
    };
  }

  return null;
}
