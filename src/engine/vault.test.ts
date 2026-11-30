import assert from 'node:assert/strict';
import { test } from 'node:test';
import { buildThreads, collectOtpItems, collectReminders, filterThreads } from './store';
import type { RawSms } from './types';

const sms = (id: number, threadId: number, sender: string, body: string): RawSms => ({
  id, threadId, sender, body, timestampMs: 1_795_336_200_000 + id, isKnownContact: false, isOutgoing: false, simSlot: 0,
});
const state = {
  messages: [
    sms(1, 1, 'AX-TESTBK-T', 'Your sign-in OTP is 456210.'),
    sms(2, 2, 'VM-FKART-T', 'Your order has been delivered.'),
  ],
  archivedThreadIds: [], blockedSenders: [], completedReminderSmsIds: [],
};

test('vaulted threads leave lists, search, OTPs and reminders but are still built', () => {
  const plain = buildThreads(state);
  assert.deepEqual(filterThreads(plain, 'All', 'all', '').map(t => t.threadId).sort(), [1, 2]);
  const threads = buildThreads({ ...state, vaultThreadIds: [1] });
  assert.equal(threads.length, 2, 'the thread itself is kept so the vault can read it');
  assert.deepEqual(filterThreads(threads, 'All', 'all', '').map(t => t.threadId), [2]);
  assert.deepEqual(filterThreads(threads, { tab: 'OTP' }, 'all', ''), []);
  assert.deepEqual(filterThreads(threads, 'Archived', 'all', ''), []);
  assert.equal(filterThreads(threads, 'All', 'all', 'sign-in').length, 0);
  assert.equal(collectOtpItems(plain, 0).length, 1);
  assert.equal(collectOtpItems(threads, 0).length, 0);
  assert.equal(collectReminders(threads, []).length, 0);
});
