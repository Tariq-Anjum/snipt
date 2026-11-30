import assert from 'node:assert/strict';
import { test } from 'node:test';
import { reconcileVault, type VaultConversation } from './manualVault';
import type { ThreadRow } from './types';

const row = (threadId: number, messageCount: number, latestMessageId: number) =>
  ({ threadId, messageCount, latestMessageId, displayName: 'T' + threadId }) as ThreadRow;
const entry = (id: number, ...messageIds: number[]): VaultConversation => ({
  id, title: 'T' + id, messages: messageIds.map((messageId) => ({ id: messageId, body: 'b', outgoing: false })),
});
const rebuilt: number[] = [];
const copy = async (thread: ThreadRow) => { rebuilt.push(thread.threadId); return entry(thread.threadId, 100 + thread.threadId); };
const rows = new Map([[1, row(1, 2, 12)], [2, row(2, 1, 21)]]);
const load = async (id: number) => rows.get(id) ?? null;

test('an up-to-date copy is kept as it is', async () => {
  rebuilt.length = 0;
  const saved = [entry(1, 11, 12), entry(2, 21)];
  const result = await reconcileVault(saved, [1, 2], load, copy);
  assert.equal(result.changed, false);
  assert.deepEqual(result.entries, saved);
  assert.deepEqual(rebuilt, []);
});

test('new messages in a hidden thread, a missing entry and an unreadable copy are rebuilt from the store', async () => {
  rebuilt.length = 0;
  const stale = await reconcileVault([entry(1, 11), entry(2, 21)], [1, 2], load, copy);
  assert.deepEqual(rebuilt, [1]);
  assert.equal(stale.changed, true);
  rebuilt.length = 0;
  const restored = await reconcileVault([], [1, 2], load, copy);
  assert.deepEqual(rebuilt, [1, 2]);
  assert.equal(restored.entries.length, 2);
});

test('entries for threads no longer in the vault or no longer stored are dropped', async () => {
  rebuilt.length = 0;
  const result = await reconcileVault([entry(1, 11, 12), entry(2, 21), entry(3, 31)], [1, 9], load, copy);
  assert.deepEqual(result.entries.map((e) => e.id), [1]);
  assert.equal(result.changed, true);
  assert.deepEqual(rebuilt, []);
});
