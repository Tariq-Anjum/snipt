import { call } from './core';
import { searchThreads, threadsPage } from './threads';
import type { InboxCounts, InboxFilter, SimFilter, ThreadCursor, ThreadPage, ThreadRow } from './types';
import { temporaryInboxTab } from './temporaryInboxTab';

export const INBOX_TABS = ['All', 'OTP', 'Personal', 'Banking', 'Transactions', 'Trading', 'Loyalty', 'Promotion', 'Vault'] as const;
export type InboxTab = typeof INBOX_TABS[number];
export type InboxViewFilter = InboxTab | 'RCS' | 'Starred' | 'Archived';
export type InboxTabCounts = InboxCounts & {
  tabs?: Partial<Record<InboxTab, number>>;
  latestOtpTs?: number | null;
  newestOtpMs?: number;
};

function loadEngineClassifier() {
  try {
    return import.meta.glob('../engine/inboxTab.ts', { eager: true, import: 'inboxTab' })['../engine/inboxTab.ts'] as typeof temporaryInboxTab | undefined;
  } catch {
    // Node runs the tests without Vite's glob transform.
    return undefined;
  }
}
const engineInboxTab = loadEngineClassifier();

export function rowInboxTab(row: ThreadRow & { inboxTab?: InboxTab }, isSavedContact = false): InboxTab {
  if (row.inboxTab && INBOX_TABS.includes(row.inboxTab)) return row.inboxTab;
  return (engineInboxTab ?? temporaryInboxTab)({
    sender: row.sender,
    senderKind: row.senderKind,
    body: row.preview,
    classification: row.classification,
    financeParsed: row.latestTransaction ?? undefined,
    isSavedContact: isSavedContact || row.senderKind.type === 'Contact',
    hasOtp: row.latestHasOtp,
  });
}

export function tabPage(filter: InboxFilter, sim: SimFilter, after: ThreadCursor | null, limit: number, tab?: InboxTab) {
  return tab ? call<ThreadPage>('threads_page', { filter, sim: sim === 'all' ? null : sim, after, limit, tab })
    : threadsPage(filter, sim, after, limit);
}

export function tabSearch(filter: InboxFilter, sim: SimFilter, query: string, limit: number, tab?: InboxTab) {
  return tab ? call<ThreadRow[]>('search', { filter, sim: sim === 'all' ? null : sim, query, limit, tab })
    : searchThreads(filter, sim, query, limit);
}

export async function collectThreads(filter: InboxFilter, sim: SimFilter, query = '', tab?: InboxTab) {
  if (query) return tabSearch(filter, sim, query, 500, tab);
  const rows: ThreadRow[] = [];
  let after = null;
  do {
    const page = await tabPage(filter, sim, after, 500, tab);
    rows.push(...page.threads);
    after = page.next;
  } while (after);
  return rows;
}
