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
      resume: async () => { callsF.push('resume'); throw new AmbiguousTradeSourceError('ambiguous', 2, '12 Nov', 0, 2); },
      lock: async (p) => { callsF.push(`lock:${p}`); },
    }),
    AmbiguousTradeSourceError,
  );
  assert.deepEqual(callsF, ['status', 'unlock', 'resume', 'lock:android']);

  const src = readFileSync(new URL('./manualVault.ts', import.meta.url), 'utf8');
  assert.doesNotMatch(src, /deleteMessages|deleteDuplicateCandidate|keepUnlocked|vaultRestoreCancel/);
});

test('abort during restore unlock records cancel before locking, then late auth success never installs or resumes', async () => {
  // Mocked native gate modelling vaultRestoreAbort(attemptId?) -> cancel under attemptLock, then lock, on one call.
  const events: string[] = [];
  let installedKey: string | null = null;
  let sessionLocked = true;
  let activeAttempt: number | null = null;
  let cancelled = false;
  let cancelledInUi = false;
  let resumeCalled = false;

  const nativeAbort = async (attemptId?: number) => {
    if (activeAttempt !== null && (attemptId === undefined || activeAttempt === attemptId)) {
      cancelled = true;
      events.push('abort:cancel');
    }
    sessionLocked = true;
    installedKey = null;
    events.push('abort:lock');
  };

  let triggerAuthSuccess!: () => void;
  const authSucceeded = new Promise<void>((r) => { triggerAuthSuccess = r; });
  let unlockStarted!: () => void;
  const inFlight = new Promise<void>((r) => { unlockStarted = r; });

  const flow = unlockAndResumeRestore('123456', {
    status: async () => ({ ok: false, configured: true, mode: 'biometric' }),
    beginAttempt: async () => {
      activeAttempt = 7;
      cancelled = false;
      events.push('begin:7');
      return { attemptId: 7 };
    },
    abortAttempt: nativeAbort,
    isCancelled: () => cancelledInUi,
    unlock: async (_p, _m, _pin, attemptId) => {
      unlockStarted();
      // Auth succeeds after abort already ran.
      await authSucceeded;
      events.push('auth:succeeded');
      if (attemptId !== undefined && (attemptId !== activeAttempt || cancelled)) {
        events.push('install:refused');
        throw new Error('Restore unlock was cancelled');
      }
      installedKey = 'derived-vault-key';
      sessionLocked = false;
      events.push('install:ok');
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

  // Wait until auth prompt is in flight, then user leaves -> single abort call, then late auth success arrives.
  await inFlight;
  cancelledInUi = true;
  await nativeAbort(7);
  triggerAuthSuccess();

  await assert.rejects(flow, /Restore unlock was cancelled/);
  assert.deepEqual(events, ['begin:7', 'abort:cancel', 'abort:lock', 'auth:succeeded', 'install:refused']);
  assert.equal(installedKey, null);
  assert.equal(resumeCalled, false);
  assert.equal(sessionLocked, true);

  // Also covers leaving right after beginAttempt before unlock starts: abortAttempt runs and unlock/resume never do.
  let cancelled2 = false;
  let unlocked2 = false;
  let resumed2 = false;
  const abortCalls2: Array<number | undefined> = [];
  const res2 = await unlockAndResumeRestore('123456', {
    status: async () => ({ ok: false, configured: true, mode: 'pin' }),
    beginAttempt: async () => ({ attemptId: 8 }),
    abortAttempt: async (id) => { abortCalls2.push(id); },
    onAttempt: () => { cancelled2 = true; },
    isCancelled: () => cancelled2,
    unlock: async () => { unlocked2 = true; },
    resume: async () => { resumed2 = true; return SAMPLE_REPORT; },
    lock: async () => {},
  });
  assert.equal(res2, null);
  assert.deepEqual(abortCalls2, [8]);
  assert.equal(unlocked2, false);
  assert.equal(resumed2, false);
});
