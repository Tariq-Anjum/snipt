import { defaultSavingsGoals, type ManualTransaction, type SavingsGoal, type TransactionOverride } from './personalFinance';
import { createSeedStockTrades, type StockTrade } from './stocks';

/** localStorage keys the pre-database UI used for the portfolio. They are left in place as a backup. */
export const LEGACY_PORTFOLIO_KEYS = {
  trades: 'snipt-stock-trades-v1',
  quotes: 'snipt-stock-ltp-v1',
  transactions: 'snipt-manual-txns-v1',
  overrides: 'snipt-txn-overrides-v1',
  goals: 'snipt-savings-goals-v1',
  epf: 'snipt-epf-balance-v1',
} as const;
export const LEGACY_PORTFOLIO_DONE_KEY = 'snipt-legacy-portfolio-imported-v1';

type StorageReader = Pick<Storage, 'getItem'>;

function readJson(storage: StorageReader, key: string): unknown {
  try {
    const raw = storage.getItem(key);
    return raw ? JSON.parse(raw) : undefined;
  } catch {
    return undefined;
  }
}

const sameFields = (a: object, b: object, fields: string[]) =>
  fields.every(field => (a as Record<string, unknown>)[field] === (b as Record<string, unknown>)[field]);

/** The demo trades the old UI showed before the user entered anything; they are not real holdings. */
function isDemoTrade(trade: StockTrade, demo: StockTrade[]): boolean {
  return demo.some(seed => seed.id === trade.id &&
    sameFields(seed, trade, ['symbol', 'side', 'quantity', 'price', 'fees']));
}

function isDemoGoal(goal: SavingsGoal): boolean {
  return defaultSavingsGoals().some(seed => seed.id === goal.id &&
    sameFields(seed, goal, ['title', 'nickname', 'targetAmount', 'savedAmount', 'startDateIso', 'targetDateIso']));
}

/**
 * Reads the old localStorage portfolio (stock trades, quotes, manual transactions, overrides, goals, EPF) into the
 * `PortfolioData` JSON that `importLegacyPortfolio` takes. Demo data (seed trades, default goals, the default EPF
 * balance) is left out. Returns null when there is nothing to import.
 */
export function collectLegacyPortfolio(storage: StorageReader): string | null {
  const keys = LEGACY_PORTFOLIO_KEYS;
  const array = <T>(key: string): T[] => {
    const value = readJson(storage, key);
    return Array.isArray(value) ? value as T[] : [];
  };
  const record = (key: string): Record<string, unknown> => {
    const value = readJson(storage, key);
    return typeof value === 'object' && value !== null && !Array.isArray(value) ? value as Record<string, unknown> : {};
  };
  const demo = createSeedStockTrades(0);
  const portfolio = {
    stockTrades: array<StockTrade>(keys.trades).filter(trade => !(trade && isDemoTrade(trade, demo))),
    stockLtp: record(keys.quotes),
    manualTransactions: array<ManualTransaction>(keys.transactions),
    txnOverrides: record(keys.overrides) as Record<string, TransactionOverride>,
    savingsGoals: array<SavingsGoal>(keys.goals).filter(goal => !(goal && isDemoGoal(goal))),
    // The old UI showed a placeholder balance until the user typed one; a stored value is a real entry.
    epfBalance: Number(storage.getItem(keys.epf) ?? NaN),
  };
  const empty = portfolio.stockTrades.length + portfolio.manualTransactions.length + portfolio.savingsGoals.length +
    Object.keys(portfolio.stockLtp).length + Object.keys(portfolio.txnOverrides).length === 0 &&
    !Number.isFinite(portfolio.epfBalance);
  return empty ? null : JSON.stringify({ ...portfolio, epfBalance: Number.isFinite(portfolio.epfBalance) ? portfolio.epfBalance : null });
}

/**
 * Runs the one-time import: skipped when it already ran, otherwise collects the old data, imports it, and marks
 * the run done. A failed import does not set the flag, so it is retried on the next start.
 */
export async function runLegacyPortfolioImport(
  storage: Pick<Storage, 'getItem' | 'setItem'>,
  importFn: (json: string) => Promise<{ imported: number; skipped: number }>
): Promise<{ imported: number; skipped: number } | null> {
  if (storage.getItem(LEGACY_PORTFOLIO_DONE_KEY)) return null;
  const json = collectLegacyPortfolio(storage);
  const report = json ? await importFn(json) : null;
  storage.setItem(LEGACY_PORTFOLIO_DONE_KEY, new Date().toISOString());
  return report;
}
