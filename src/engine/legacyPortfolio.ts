import { defaultSavingsGoals, type ManualTransaction, type SavingsGoal, type TransactionOverride } from './personalFinance';
import type { PortfolioMergeReport } from './portfolioMerge';
import { createSeedStockTrades, type StockTrade } from './stocks';

/** localStorage keys the pre-database UI used for the portfolio. */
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

type LegacyStorage = Pick<Storage, 'getItem' | 'setItem' | 'removeItem'>;
type LegacyTradeSource = Partial<StockTrade> & {
  sourceMessageId?: unknown;
  rawSmsHash?: unknown;
};

export function isLegacySmsTrade(trade: LegacyTradeSource): boolean {
  return trade.source === 'sms' || trade.sourceSmsId != null || trade.sourceMessageId != null ||
    trade.rawSmsHash != null || (typeof trade.id === 'string' && /^sms-(?:trd|div)-/.test(trade.id));
}

export function cleanLegacyTrades(storage: LegacyStorage, messageIds?: readonly number[]): void {
  if (messageIds && !storage.getItem(LEGACY_PORTFOLIO_DONE_KEY)) return;
  const key = LEGACY_PORTFOLIO_KEYS.trades;
  const original = storage.getItem(key);
  if (original === null) return;

  let value: unknown;
  try {
    value = JSON.parse(original);
  } catch {
    storage.removeItem(key);
    return;
  }
  if (!Array.isArray(value)) {
    storage.removeItem(key);
    return;
  }

  const ids = new Set(messageIds);
  let changed = false;
  const retained = value.filter((trade: LegacyTradeSource | null) => {
    if (!trade || typeof trade !== 'object') return true;
    const encodedId = typeof trade.id === 'string' ? /^sms-(?:trd|div)-(\d+)-/.exec(trade.id)?.[1] : undefined;
    const sourceIds = [trade.sourceSmsId, trade.sourceMessageId, encodedId]
      .filter((id) => typeof id === 'number' || typeof id === 'string')
      .map(Number);
    // Remove the browser copy after the database import, including trades already in the vault.
    if (messageIds ? sourceIds.some((id) => Number.isSafeInteger(id) && id > 0 && ids.has(id)) : isLegacySmsTrade(trade)) {
      changed = true;
      return false;
    }
    if (!messageIds && 'sourceBody' in trade) {
      delete trade.sourceBody;
      changed = true;
    }
    return true;
  });
  if (changed) {
    if (retained.length) storage.setItem(key, JSON.stringify(retained));
    else storage.removeItem(key);
  }
}

/** The done flag is written after both import and local cleanup succeed. */
export async function runLegacyPortfolioImport(
  storage: LegacyStorage,
  importFn: (json: string) => Promise<PortfolioMergeReport>
): Promise<PortfolioMergeReport | null> {
  const done = storage.getItem(LEGACY_PORTFOLIO_DONE_KEY);
  const json = done ? null : collectLegacyPortfolio(storage);
  const report = json ? await importFn(json) : null;
  cleanLegacyTrades(storage);
  if (!done) storage.setItem(LEGACY_PORTFOLIO_DONE_KEY, new Date().toISOString());
  return report;
}
