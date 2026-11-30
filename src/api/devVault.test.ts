import assert from 'node:assert/strict';
import { test } from 'node:test';
import { dispatch } from './devFallback';
import type { InboxCounts, ThreadPage } from './types';
import type { VaultMoveOutcome } from './threads';
import { vaultCleanupWarnings } from './manualVault';

const page = async (extra: object = {}) =>
  (await dispatch('threads_page', { filter: 'All', sim: null, after: null, limit: 500, ...extra })) as ThreadPage;

test('moving a thread to the vault hides it everywhere and moving it back restores it', async () => {
  const before = await page();
  const target = before.threads[0];
  const countsBefore = (await dispatch('inbox_counts', { sim: null })) as InboxCounts;

  const moved = (await dispatch('set_threads_vaulted', { threadIds: [target.threadId, 987654321], vaulted: true })) as VaultMoveOutcome;
  const { messageIds, ...cleanup } = moved;
  assert.ok(messageIds.length > 0);
  assert.deepEqual(cleanup, { databaseCleanupFailed: false, notificationCleanupFailed: false, widgetCleanupFailed: false });
  assert.deepEqual(await dispatch('vault_thread_ids', {}), [target.threadId], 'unknown ids are ignored');
  assert.ok(!(await page()).threads.some((row) => row.threadId === target.threadId));
  assert.ok(!(await page({ tab: 'All' })).threads.some((row) => row.threadId === target.threadId));
  const hits = (await dispatch('search', { filter: 'All', sim: null, query: target.displayName, limit: 100 })) as unknown[];
  assert.ok(!hits.some((row) => (row as { threadId: number }).threadId === target.threadId));
  const counts = (await dispatch('inbox_counts', { sim: null })) as InboxCounts;
  assert.equal(counts.tabs!.All, countsBefore.tabs!.All - 1);
  assert.ok(await dispatch('get_thread', { threadId: target.threadId }), 'the vault can still read it by id');

  // The membership travels in the encrypted backup.
  const backup = (await dispatch('backup_create', { passphrase: 'correct horse battery' })) as { content: string };
  await dispatch('set_threads_vaulted', { threadIds: [target.threadId], vaulted: false });
  assert.deepEqual(await dispatch('vault_thread_ids', {}), []);
  assert.ok((await page()).threads.some((row) => row.threadId === target.threadId));
  await dispatch('backup_restore', { content: backup.content, passphrase: 'correct horse battery' });
  assert.deepEqual(await dispatch('vault_thread_ids', {}), [target.threadId]);
  await dispatch('set_threads_vaulted', { threadIds: [target.threadId], vaulted: false });
});

test('search pages with an offset', async () => {
  const all = (await dispatch('search', { filter: 'All', sim: null, query: '', limit: 500 })) as Array<{ threadId: number }>;
  const second = (await dispatch('search', { filter: 'All', sim: null, query: '', limit: 2, offset: 2 })) as Array<{ threadId: number }>;
  assert.deepEqual(second.map((row) => row.threadId), all.slice(2, 4).map((row) => row.threadId));
});

test('vault cleanup reports each preview and database result separately', () => {
  const messages = vaultCleanupWarnings({
    messageIds: [1], databaseCleanupFailed: true, notificationCleanupFailed: false, widgetCleanupFailed: true,
  });
  assert.equal(messages.length, 2);
  assert.match(messages[0], /database/);
  assert.match(messages[1], /widget/);
});
