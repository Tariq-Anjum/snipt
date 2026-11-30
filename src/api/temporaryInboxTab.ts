import type { InboxTab } from './inboxTabs';
import type { ThreadRow } from './types';

// shortcut: previews lack the full message, replace this fallback with the engine module at integration.
export function temporaryInboxTab(input: Pick<ThreadRow, 'sender' | 'senderKind' | 'classification'> & {
  body: string;
  financeParsed?: NonNullable<ThreadRow['latestTransaction']>;
  isSavedContact: boolean;
  hasOtp: boolean;
}): InboxTab {
  const { sender, senderKind, body, classification, financeParsed, isSavedContact, hasOtp } = input;
  if (hasOtp) return 'OTP';
  if (isSavedContact || (senderKind.type === 'PhoneNumber' && classification.category === 'Personal')) return 'Personal';
  if (/cdsl|nsdl|zerodh|groww|camson|kfin|upstox/i.test(sender) ||
      /\b(demat|contract note|mutual fund|sip|dividend|ipo allotment)\b/i.test(body)) return 'Trading';
  if (financeParsed || /\b(debited|credited to (?:your )?(?:a\/c|account)|available (?:balance|limit)|emi due|upi collect)\b/i.test(body)) return 'Banking';
  if (/\b(points|cashback|voucher)\b.{0,25}\b(credited|earned|redeemed|issued|expir\w*)\b/i.test(body)) return 'Loyalty';
  if (senderKind.type === 'DltHeader' && senderKind.suffix === 'Promotional') return 'Promotion';
  if (/\b(order|delivery|delivered|booked|booking|recharge|subscription|bill due)\b/i.test(body)) return 'Transactions';
  return 'Promotion';
}
