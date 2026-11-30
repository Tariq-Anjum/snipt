import assert from 'node:assert/strict';
import { test } from 'node:test';
import { otpTabExpires } from './inboxTiming';
import { collectThreads, type ThreadSource } from './inboxTabs';
import type { ThreadRow } from './types';

const rows = (count: number) => Array.from({ length: count }, (_, i) => ({ threadId: count - i, latestTs: count - i }) as ThreadRow);

function source(all: ThreadRow[]): ThreadSource {
  return {
    search: async (_filter, _sim, _query, limit = 100, _tab, offset = 0) => all.slice(offset, offset + limit),
    page: async (_filter, _sim, after, limit = 50) => {
      const start = after ? all.findIndex((row) => row.threadId === after.threadId) + 1 : 0;
      const threads = all.slice(start, start + limit);
      return { threads, next: start + limit < all.length ? { latestTs: 0, threadId: threads[threads.length - 1].threadId } : null };
    },
  };
}

test('OTP visibility has a single 15-minute deadline', () => {
  assert.equal(otpTabExpires(0), 0);
  assert.equal(otpTabExpires(1_000_000), 1_900_000);
});

test('select all pages through every search match, past the 500 per page', async () => {
  const result = await collectThreads('All', 'all', 'hdfc', undefined, 10_000, source(rows(1203)));
  assert.equal(result.rows.length, 1203);
  assert.equal(result.truncated, false);
  assert.equal(new Set(result.rows.map((row) => row.threadId)).size, 1203);
});

test('select all pages through a plain tab list', async () => {
  const result = await collectThreads('All', 'all', '', 'Banking', 10_000, source(rows(1203)));
  assert.equal(result.rows.length, 1203);
  assert.equal(result.truncated, false);
});

test('select all says so when the safety limit cuts the list short', async () => {
  const search = await collectThreads('All', 'all', 'hdfc', undefined, 600, source(rows(1203)));
  assert.equal(search.truncated, true);
  assert.ok(search.rows.length < 1203);
  const page = await collectThreads('All', 'all', '', undefined, 600, source(rows(1203)));
  assert.equal(page.truncated, true);
  const exact = await collectThreads('All', 'all', '', undefined, 600, source(rows(500)));
  assert.equal(exact.truncated, false);
});
