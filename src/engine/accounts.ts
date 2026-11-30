import bankSenders from './bankSenders.json';
import { parseSender } from './dlt';

const bankBySender = new Map(Object.entries(bankSenders).flatMap(([bank, senders]) =>
  senders.map(sender => [sender, bank] as const)));

export function bankForEntity(entity: string): string | undefined {
  return bankBySender.get(entity.toUpperCase());
}

export function accountBank(sender: string): string {
  const kind = parseSender(sender, false);
  const entity = kind.type === 'DltHeader' ? kind.entity : sender.trim().toUpperCase();
  return bankForEntity(entity) ?? entity;
}

export function canonicalAccountDigits(digits: string | null, known: ReadonlySet<string> | undefined): string | null {
  if (!digits) {
    const candidates = new Set([...known ?? []].map(value => canonicalAccountDigits(value, known)));
    return candidates.size === 1 ? [...candidates][0] : null;
  }
  if (digits.length !== 3 || !known) return digits;
  const matches = [...known].filter(value => value.length === 4 && value.endsWith(digits));
  return matches.length === 1 ? matches[0] : digits;
}

export function accountGroup(sender: string, isCreditCard: boolean): string {
  return JSON.stringify([accountBank(sender), isCreditCard]);
}
