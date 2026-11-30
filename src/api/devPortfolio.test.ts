import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import {
  devPortfolio, importDevLegacyPortfolio, restoreDevPortfolio, updateDevPortfolio,
} from './devPortfolio.ts';
import type { PortfolioData } from '../engine/portfolioData.ts';
import type { RawSms } from '../engine/types.ts';

const NOW = 1_796_000_000_000;
const goal = (id: string, title: string) => ({ id, title, nickname: title, targetAmount: 2000, savedAmount: 10,
  startDateIso: '2026-12-01', targetDateIso: '2027-02-01' });
const backup = (goals: PortfolioData['savingsGoals']): PortfolioData => ({
  stockTrades: [], stockLtp: {}, manualTransactions: [], txnOverrides: {}, savingsGoals: goals, epfBalance: null,
});

describe('Development fallback portfolio', () => {
  it('merges a restored portfolio instead of replacing the current one', () => {
    updateDevPortfolio({ kind: 'saveGoal', goal: goal('after-backup', 'Added after the backup') });
    const report = restoreDevPortfolio(backup([goal('from-backup', 'From the backup'), goal('bad', ' ')]));
    const titles = devPortfolio([]).savingsGoals.map(item => item.id).sort();
    assert.deepEqual(titles, ['after-backup', 'from-backup']);
    assert.deepEqual(report, { imported: 1, skipped: 1 });
    // Restoring the same backup again changes nothing.
    assert.deepEqual(restoreDevPortfolio(backup([goal('from-backup', 'Renamed')])), { imported: 0, skipped: 0 });
    assert.equal(devPortfolio([]).savingsGoals.find(item => item.id === 'from-backup')?.title, 'From the backup');
  });

  it('imports the legacy portfolio once and rejects non-objects', () => {
    const json = JSON.stringify({ manualTransactions: [
      { id: 'legacy-1', direction: 'Debit', amount: 40, category: 'Food', note: 'Tea', timestampMs: NOW },
    ] });
    assert.deepEqual(importDevLegacyPortfolio(json), { imported: 1, skipped: 0 });
    assert.deepEqual(importDevLegacyPortfolio(json), { imported: 0, skipped: 0 });
    assert.throws(() => importDevLegacyPortfolio('[]'));
    assert.throws(() => importDevLegacyPortfolio('nope'));
  });

  it('remembers a hidden SMS trade across reads', () => {
    const message: RawSms = { id: 1, threadId: 1, timestampMs: NOW, sender: 'AX-ZERODHA-T', isKnownContact: false,
      isOutgoing: false, simSlot: 0,
      body: 'NSE trade executed. BOUGHT 5 shares of INFY on NSE at avg price INR 1500 via Zerodha.' };
    const [trade] = devPortfolio([message]).stockTrades;
    assert.equal(trade.hidden, undefined);
    updateDevPortfolio({ kind: 'hideTrade', id: trade.id, hidden: true });
    assert.equal(devPortfolio([message]).stockTrades[0].hidden, true);
    updateDevPortfolio({ kind: 'hideTrade', id: trade.id, hidden: false });
    assert.equal(devPortfolio([message]).stockTrades[0].hidden, undefined);
  });
});
