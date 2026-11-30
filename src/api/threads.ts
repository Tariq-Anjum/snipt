import { call } from './core';
import type {
  InboxCounts,
  InboxFilter,
  InboxTab,
  SimFilter,
  ThreadCursor,
  ThreadPage,
  ThreadRow,
} from './types';

const simArg = (sim: SimFilter): number | null => (sim === 'all' ? null : sim);

export function threadsPage(
  filter: InboxFilter,
  sim: SimFilter,
  after: ThreadCursor | null,
  limit = 50,
  tab?: InboxTab
): Promise<ThreadPage> {
  return call('threads_page', { filter, sim: simArg(sim), after, limit, tab });
}

export function searchThreads(
  filter: InboxFilter,
  sim: SimFilter,
  query: string,
  limit = 100,
  tab?: InboxTab,
  offset = 0
): Promise<ThreadRow[]> {
  return call('search', { filter, sim: simArg(sim), query, limit, tab, offset });
}

/**
 * Moves conversations into the vault (hidden from every list) or back to the inbox. `cleanupFailed`: the move is
 * saved but their old notifications or widget previews could not be cleared.
 */
export function setThreadsVaulted(threadIds: number[], vaulted: boolean): Promise<{ cleanupFailed: boolean }> {
  return call('set_threads_vaulted', { threadIds, vaulted });
}

export function vaultThreadIds(): Promise<number[]> {
  return call('vault_thread_ids');
}

export function vaultMigrationPending(): Promise<boolean> {
  return call('vault_migration_pending');
}

export function getThread(threadId: number): Promise<ThreadRow | null> {
  return call('get_thread', { threadId });
}

/** Per-filter thread counts, unread badge, total messages, capacity (10,000). */
export function inboxCounts(sim: SimFilter = 'all'): Promise<InboxCounts> {
  return call('inbox_counts', { sim: simArg(sim) });
}

export function archiveThread(threadId: number, archived: boolean): Promise<void> {
  return call('archive', { threadId, archived });
}

export function blockSender(sender: string, blocked: boolean): Promise<void> {
  return call('block', { sender, blocked });
}
