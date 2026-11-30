import { useMemo, useState, type FormEvent } from 'react';
import type { BudgetPeriod, FinanceSummary } from '../api';
import type { ManualTransaction } from '../engine/personalFinance';
import { getCycleWindow } from '../engine/budget';
import { formatInr } from '../utils/format';

export function BudgetHistory({ summary, manual, period, nowMs, limit, onChangeLimit }: {
  summary: FinanceSummary;
  manual: ManualTransaction[];
  period: BudgetPeriod;
  nowMs: number;
  limit: number;
  onChangeLimit: (limit: number) => void;
}) {
  const [draft, setDraft] = useState('');
  const current = getCycleWindow(period.resetDay, nowMs);
  const history = useMemo(() => {
    const months = Array.from({ length: 6 }, () => ({ startMs: 0, endMs: 0, spent: 0 }));
    let before = current.startMs;
    for (const month of months) {
      const window = getCycleWindow(period.resetDay, before - 1);
      Object.assign(month, { startMs: window.startMs, endMs: window.endMs });
      before = window.startMs;
    }
    function add(timestamp: number, amount: number) {
      const window = months.find((month) => timestamp >= month.startMs && timestamp <= month.endMs);
      if (window) window.spent += amount;
    }
    for (const { txn, timestampMs } of summary.transactions) {
      // Card-bill payments and own-account transfers are not spend (the card spends they settle already count).
      if (txn.direction === 'Debit' && !txn.kind && (!txn.currency || txn.currency === 'INR')) add(timestampMs, txn.amount);
    }
    for (const { direction, timestampMs, amount } of manual) {
      if (direction === 'Debit') add(timestampMs, amount);
    }
    return months.filter(({ spent }) => spent > 0).map(({ startMs, spent }) => ({
      label: new Date(startMs).toLocaleDateString('en-IN', { month: 'long', year: 'numeric' }),
      spent,
    }));
  }, [summary.transactions, manual, period.resetDay, current.startMs]);
  const recent = history.slice(0, 3);
  const recommended = recent.length ? Math.ceil(recent.reduce((sum, row) => sum + row.spent, 0) / recent.length / 100) * 100 : 0;
  const save = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const value = Number(draft);
    if (draft && Number.isFinite(value) && value >= 0) onChangeLimit(value);
    setDraft('');
  };

  return <section className="rounded-3xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 glass-panel p-5 space-y-3">
    <h2 className="font-display font-bold">Monthly budget and history</h2>
    <form onSubmit={save} className="flex flex-wrap items-end gap-2">
      <label className="flex flex-col gap-1 text-xs font-semibold">Monthly budget (₹)
        <input type="number" min={0} max={1000000000} step={1} value={draft} placeholder={String(Math.round(limit))}
          onChange={(event) => setDraft(event.target.value)} className="w-36 rounded-lg border border-slate-300 dark:border-slate-700 bg-transparent px-2 py-1.5" />
      </label>
      <button type="submit" disabled={!draft} className="rounded-lg px-3 py-2 text-xs font-semibold snipt-accent-bg snipt-accent-on-solid disabled:opacity-40">Save monthly budget</button>
    </form>
    <p className="text-xs text-slate-700 dark:text-slate-300">The monthly budget is shared across your category limits.</p>
    {recommended > 0 && <button type="button" onClick={() => setDraft(String(recommended))} className="text-sm font-bold snipt-accent-text">
      Use recommended {formatInr(recommended)}
    </button>}
    {history.length > 0 ? <ul className="divide-y divide-slate-200 dark:divide-slate-800">
      {history.map(({ label, spent }) => <li key={label} className="flex justify-between gap-2 py-2 text-sm"><span>{label}</span><strong>{formatInr(spent)}</strong></li>)}
    </ul> : <p className="text-sm text-slate-700 dark:text-slate-300">Previous months appear here when you have recorded spending.</p>}
  </section>;
}
