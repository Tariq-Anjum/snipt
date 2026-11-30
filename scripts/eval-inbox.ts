import { readFileSync } from 'node:fs';
import { defaultEngine } from '../src/engine';
import { INBOX_TABS, inboxTab, type InboxTab } from '../src/engine/inboxTab';
import type { RawSms } from '../src/engine/types';

function loadSet(name: string, minRows: number) {
  const lines = readFileSync(new URL(`../fixtures/${name}`, import.meta.url), 'utf8')
    .split('\n').filter(line => line && !line.startsWith('#'));
  if (lines.length < minRows || new Set(lines).size !== lines.length) throw new Error(`Invalid fixture set ${name}`);
  return lines.map((line, index) => {
    const [tab, sender, body, saved] = line.split('\t');
    if (!INBOX_TABS.includes(tab as InboxTab) || !sender || !body) throw new Error(`Invalid row ${index + 1} in ${name}`);
    const sms: RawSms = {
      id: index + 1, threadId: index + 1, timestampMs: 1796000000000,
      sender, body, isKnownContact: saved === 'yes', isOutgoing: false, simSlot: 0,
    };
    return { tab: tab as InboxTab, sms };
  });
}

/** Training set: gen-fixtures forces every row to pass. */
export const labelledInbox = () => loadSet('inbox-sms.tsv', 150);
/** Held-out set: never tuned row by row and never forced to pass; only reported. */
export const heldOutInbox = () => loadSet('inbox-sms-heldout.tsv', 80);

/** Finance held-out set: expected transaction and reminder per message. */
export function heldOutFinance() {
  const lines = readFileSync(new URL('../fixtures/finance-sms-heldout.tsv', import.meta.url), 'utf8')
    .split('\n').filter(line => line && !line.startsWith('#'));
  return lines.map((line, index) => {
    const [txn, rem, sender, body] = line.split('\t');
    if (!txn || !rem || !sender || !body) throw new Error(`Invalid finance row ${index + 1}`);
    const sms: RawSms = {
      id: index + 1, threadId: index + 1, timestampMs: 1796000000000,
      sender, body, isKnownContact: false, isOutgoing: false, simSlot: 0,
    };
    return { txn, rem, sms };
  });
}

/** Compact description of what the engine extracted, in the fixture's own notation. */
export function describeFinance(sms: RawSms) {
  const { transaction: t, reminder: r } = defaultEngine.analyzeMessage(sms);
  const txn = t ? `txn:${t.direction}:${t.amount}:${t.accountLast4 ?? '-'}:${t.kind ?? '-'}` : 'none';
  const rem = r?.kind === 'BillDue' ? `rem:${r.amount ?? '-'}:${r.dateText ?? '-'}` : '-';
  return { txn, rem };
}

function evaluate(rows: ReturnType<typeof labelledInbox>) {
  return rows.map(({ sms, tab }) => {
    const parsed = defaultEngine.analyzeMessage(sms);
    const { senderKind, classification, transaction, otp } = parsed;
    const predicted = inboxTab({ ...sms, senderKind, classification, financeParsed: transaction,
      isSavedContact: sms.isKnownContact, hasOtp: otp !== null });
    const legacy = otp ? 'OTP'
      : classification.category === 'Personal' ? 'Personal'
      : classification.category === 'Transactions' ? transaction ? 'Banking' : 'Transactions'
      : classification.category === 'Priority' ? 'Transactions' : 'Promotion';
    return { tab, predicted, legacy, sms };
  });
}

function reportFinance() {
  const rows = heldOutFinance().map(row => ({ ...row, got: describeFinance(row.sms) }));
  const right = rows.filter(row => row.got.txn === row.txn && row.got.rem === row.rem).length;
  console.log(`finance held-out: ${rows.length} labelled messages, accuracy ${(100 * right / rows.length).toFixed(1)}% (${right}/${rows.length})`);
  if (process.argv.includes('--misses')) {
    for (const { txn, rem, got, sms } of rows) {
      if (got.txn !== txn || got.rem !== rem) console.log(`want ${txn} ${rem} got ${got.txn} ${got.rem}: ${sms.body}`);
    }
  }
}

if (process.argv[1] && import.meta.url === new URL(process.argv[1], 'file://').href) {
  const field = process.argv.includes('--legacy') ? 'legacy' : 'predicted';
  const percent = (n: number, d: number) => d ? `${(100 * n / d).toFixed(1)}%` : 'n/a';
  for (const [label, load] of [['training', labelledInbox], ['held-out', heldOutInbox]] as const) {
    const rows = evaluate(load());
    const right = rows.filter(row => row.tab === row[field]).length;
    console.log(`${label}: ${rows.length} labelled messages (${field}), accuracy ${percent(right, rows.length)} (${right}/${rows.length})`);
    console.log('Tab\tSupport\tPrecision\tRecall');
    for (const tab of INBOX_TABS) {
      const actual = rows.filter(row => row.tab === tab).length;
      const predicted = rows.filter(row => row[field] === tab).length;
      const correct = rows.filter(row => row.tab === tab && row[field] === tab).length;
      console.log(`${tab}\t${actual}\t${percent(correct, predicted)}\t${percent(correct, actual)}`);
    }
    if (process.argv.includes('--misses')) {
      for (const { sms, tab, ...row } of rows) {
        if (row[field] !== tab) console.log(`${tab} → ${row[field]}: ${sms.body}`);
      }
    }
  }
  reportFinance();
}
