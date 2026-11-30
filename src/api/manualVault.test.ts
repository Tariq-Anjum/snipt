import assert from 'node:assert/strict';
import { test } from 'node:test';
import { loadVaultConversations, type VaultConversation } from './manualVault';
import type { ThreadRow } from './types';

const load = async (id: number) =>
  id < 3 ? ({ threadId: id, displayName: 'T' + id, sender: 'S' + id }) as ThreadRow : null;

test('opening the vault reads current messages and skips missing threads', async () => {
  let version = 1;
  const copy = async (row: ThreadRow): Promise<VaultConversation> => ({
    id: row.threadId,
    title: row.displayName,
    address: row.sender,
    messages: [{ id: version, body: 'message', outgoing: false, attachments: [] }],
  });
  const first = await loadVaultConversations([1, 3], load, copy);
  version = 2;
  const next = await loadVaultConversations([1, 3], load, copy);
  assert.deepEqual(first.map((v) => v.messages[0].id), [1]);
  assert.deepEqual(next.map((v) => v.messages[0].id), [2]);
});

test('a restored thread with a different key does not prevent opening other threads', async () => {
  const copy = async (row: ThreadRow): Promise<VaultConversation> => {
    if (row.threadId === 1) throw new Error('vault_original_key_needed');
    return { id: row.threadId, title: row.displayName, address: row.sender, messages: [] };
  };
  const entries = await loadVaultConversations([1, 2], load, copy);
  assert.deepEqual(entries.map((v) => [v.id, !!v.unavailable]), [[1, true], [2, false]]);
});
