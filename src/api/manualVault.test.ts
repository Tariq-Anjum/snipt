import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { AmbiguousTradeSourceError } from './backup';
import {
  loadVaultConversations,
  unlockAndResumeRestore,
  type VaultConversation,
} from './manualVault';
import type { RestoreReport, ThreadRow } from './types';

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

const SAMPLE_REPORT: RestoreReport = {
  ingest: { inserted: 1, skippedExisting: 2, threadsTouched: 1 },
  archivedThreads: 0,
  blockedSenders: 0,
  remappedMessages: 0,
};

test('unlockAndResumeRestore unlocks, resumes, locks, and handles errors and ambiguity', async () => {
  // (a) configured PIN vault: status -> unlock -> resume(true) -> lock
  const calls: string[] = [];
  const report = await unlockAndResumeRestore('123456', {
    status: async () => { calls.push('status'); return { ok: false, configured: true, mode: 'pin' }; },
    unlock: async (p, m, pin) => { calls.push(`unlock:${p}:${m}:${pin}`); },
    resume: async (proceed) => { calls.push(`resume:${proceed}`); return SAMPLE_REPORT; },
    lock: async (p) => { calls.push(`lock:${p}`); },
  });
  assert.deepEqual(calls, ['status', 'unlock:android:pin:123456', 'resume:true', 'lock:android']);
  assert.deepEqual(report, SAMPLE_REPORT);

  // (b) unlock rejects -> resume never called, lock still called, error propagates
  const callsB: string[] = [];
  await assert.rejects(
    unlockAndResumeRestore('123456', {
      status: async () => { callsB.push('status'); return { ok: false, configured: true, mode: 'pin' }; },
      unlock: async () => { callsB.push('unlock'); throw new Error('bad pin'); },
      resume: async () => { callsB.push('resume'); return SAMPLE_REPORT; },
      lock: async (p) => { callsB.push(`lock:${p}`); },
    }),
    /bad pin/,
  );
  assert.deepEqual(callsB, ['status', 'unlock', 'lock:android']);

  // (c) resume rejects -> lock still called, error propagates
  const callsC: string[] = [];
  await assert.rejects(
    unlockAndResumeRestore('', {
      status: async () => { callsC.push('status'); return { ok: false, configured: true, mode: 'biometric' }; },
      unlock: async (p, m) => { callsC.push(`unlock:${p}:${m}`); },
      resume: async () => { callsC.push('resume'); throw new Error('resume failed'); },
      lock: async (p) => { callsC.push(`lock:${p}`); },
    }),
    /resume failed/,
  );
  assert.deepEqual(callsC, ['status', 'unlock:android:biometric', 'resume', 'lock:android']);

  // (d) status.configured === false -> rejects with "Set up the Vault", unlock/resume not called
  const callsD: string[] = [];
  await assert.rejects(
    unlockAndResumeRestore('123456', {
      status: async () => { callsD.push('status'); return { ok: false, configured: false }; },
      unlock: async () => { callsD.push('unlock'); },
      resume: async () => { callsD.push('resume'); return SAMPLE_REPORT; },
      lock: async () => { callsD.push('lock'); },
    }),
    /Set up the Vault/,
  );
  assert.deepEqual(callsD, ['status']);

  // (e) resume resolves null -> returns null, lock called
  const callsE: string[] = [];
  const resE = await unlockAndResumeRestore('123456', {
    status: async () => { callsE.push('status'); return { ok: false, configured: true, mode: 'pin' }; },
    unlock: async () => { callsE.push('unlock'); },
    resume: async () => { callsE.push('resume'); return null; },
    lock: async (p) => { callsE.push(`lock:${p}`); },
  });
  assert.equal(resE, null);
  assert.deepEqual(callsE, ['status', 'unlock', 'resume', 'lock:android']);

  // AmbiguousTradeSourceError still locks restore-scoped unlock immediately (no vault session held)
  const callsF: string[] = [];
  await assert.rejects(
    unlockAndResumeRestore('123456', {
      status: async () => { callsF.push('status'); return { ok: false, configured: true, mode: 'pin' }; },
      unlock: async () => { callsF.push('unlock'); },
      resume: async () => { callsF.push('resume'); throw new AmbiguousTradeSourceError('ambiguous', 2, '12 Nov'); },
      lock: async (p) => { callsF.push(`lock:${p}`); },
    }),
    AmbiguousTradeSourceError,
  );
  assert.deepEqual(callsF, ['status', 'unlock', 'resume', 'lock:android']);

  const src = readFileSync(new URL('./manualVault.ts', import.meta.url), 'utf8');
  assert.doesNotMatch(src, /deleteMessages|deleteDuplicateCandidate|keepUnlocked/);
});

test('cancel during restore unlock never installs key, never resumes, and stays locked', async () => {
  // (1) Cancel arrives while native auth is in flight; when auth succeeds later, native gate discards key without installing.
  let installedKey: string | null = null;
  let sessionLocked = true;
  const cancelledAttempts = new Set<number>();
  let currentAttempt = 0;
  let cancelledInUi = false;
  let resumeCalled = false;

  let resolveAuth!: () => void;
  const authDone = new Promise<void>((r) => { resolveAuth = r; });

  const flow = unlockAndResumeRestore('123456', {
    status: async () => ({ ok: false, configured: true, mode: 'pin' }),
    beginAttempt: async () => ({ attemptId: ++currentAttempt }),
    cancelAttempt: async (id) => {
      if (id !== undefined) cancelledAttempts.add(id);
      sessionLocked = true;
      installedKey = null;
    },
    onAttempt: () => {
      // Simulate user leaving / cancelling while auth is in flight.
      cancelledInUi = true;
      cancelledAttempts.add(currentAttempt);
      sessionLocked = true;
    },
    isCancelled: () => cancelledInUi,
    unlock: async (_p, _m, _pin, attemptId) => {
      await authDone;
      // Atomic native check-and-install before installing derived key.
      if (attemptId !== undefined && (attemptId !== currentAttempt || cancelledAttempts.has(attemptId))) {
        throw new Error('Restore unlock was cancelled');
      }
      installedKey = 'derived-vault-key';
      sessionLocked = false;
    },
    resume: async () => {
      resumeCalled = true;
      return SAMPLE_REPORT;
    },
    lock: async () => {
      sessionLocked = true;
      installedKey = null;
    },
  });

  // Auth finishes after cancel already happened.
  resolveAuth();
  const result = await flow;
  assert.equal(result, null);
  assert.equal(installedKey, null);
  assert.equal(resumeCalled, false);
  assert.equal(sessionLocked, true);

  // (2) Even if auth succeeds while cancelled only in native gate (UI hadn't checked yet), native check prevents install & resume.
  let nativeCancelled = false;
  let resumed2 = false;
  let key2: string | null = null;
  let locked2 = true;
  await assert.rejects(
    unlockAndResumeRestore('123456', {
      status: async () => ({ ok: false, configured: true, mode: 'biometric' }),
      beginAttempt: async () => ({ attemptId: 42 }),
      unlock: async (_p, _m, _pin, attemptId) => {
        nativeCancelled = true; // cancelled mid-auth
        if (nativeCancelled && attemptId === 42) {
          throw new Error('Restore unlock was cancelled');
        }
        key2 = 'derived-vault-key';
        locked2 = false;
      },
      resume: async () => {
        resumed2 = true;
        return SAMPLE_REPORT;
      },
      lock: async () => {
        locked2 = true;
        key2 = null;
      },
    }),
    /cancelled/,
  );
  assert.equal(key2, null);
  assert.equal(resumed2, false);
  assert.equal(locked2, true);
});
