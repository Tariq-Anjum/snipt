import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { BudgetHistory } from './BudgetHistory.tsx';
import { getCycleWindow } from '../engine/budget.ts';

const nowMs = Date.now();
const lastMonth = getCycleWindow(1, getCycleWindow(1, nowMs).startMs - 1);
const at = lastMonth.startMs + 3 * 86_400_000;
const row = (amount, kind) => ({
  smsId: 1, threadId: 1, sender: 'HDFCBK', timestampMs: at, simSlot: 0, body: '', budgetCategory: 'General',
  inActiveCycle: false,
  txn: { amount, currency: 'INR', direction: 'Debit', paymentMethod: 'Savings', accountLast4: null, merchantOrVpa: null,
    referenceId: null, availableBalance: null, isUpi: false, ...(kind ? { kind } : {}) },
});

test('card bill payments and transfers are not counted as spend in the budget history', () => {
  const summary = { transactions: [row(1000), row(45000, 'CardPayment'), row(2000, 'Transfer')] };
  const html = renderToStaticMarkup(createElement(BudgetHistory, {
    summary, manual: [], period: { resetDay: 1 }, nowMs, limit: 0, onChangeLimit() {},
  }));
  assert.match(html, /1,000/);
  assert.doesNotMatch(html, /46,000|48,000|45,000|2,000/);
});
