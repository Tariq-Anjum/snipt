import { searchThreads, threadsPage } from './threads';
import type { InboxCounts, InboxTab, InboxFilter, SimFilter, ThreadRow } from './types';

export type { InboxTab } from './types';
export const INBOX_TABS: readonly InboxTab[] = ['All', 'OTP', 'Personal', 'Banking', 'Transactions', 'Trading', 'Loyalty', 'Promotion', 'Vault'];
export type InboxViewFilter = InboxTab | 'RCS' | 'Starred' | 'Archived';
export type InboxTabCounts = InboxCounts & {
  /** Newest incoming OTP (ms); 0 when there is none. */
  newestOtpMs?: number;
};

/** The two list calls `collectThreads` uses; a parameter so tests can stand in for the core. */
export interface ThreadSource {
  page: typeof threadsPage;
  search: typeof searchThreads;
}

const PAGE = 500;
/** Select all stops here so one tap cannot load an unbounded list; the caller is told when it did. */
export const SELECT_ALL_LIMIT = 10_000;

/**
 * Every conversation matching the view: pages through the list (or the search matches) until the end.
 * `truncated` is true when the safety limit stopped it, so callers never claim "all selected" for part of a list.
 */
export async function collectThreads(
  filter: InboxFilter,
  sim: SimFilter,
  query = '',
  tab?: InboxTab,
  limit = SELECT_ALL_LIMIT,
  source: ThreadSource = { page: threadsPage, search: searchThreads },
): Promise<{ rows: ThreadRow[]; truncated: boolean }> {
  const { page: threadsPage, search: searchThreads } = source;
  const rows: ThreadRow[] = [];
  if (query) {
    for (let offset = 0; rows.length < limit; offset += PAGE) {
      const page = await searchThreads(filter, sim, query, PAGE, tab, offset);
      rows.push(...page);
      if (page.length < PAGE) return { rows, truncated: false };
    }
    return { rows, truncated: true };
  }
  let after = null;
  do {
    const page = await threadsPage(filter, sim, after, PAGE, tab);
    rows.push(...page.threads);
    after = page.next;
    if (after && rows.length >= limit) return { rows, truncated: true };
  } while (after);
  return { rows, truncated: false };
}
