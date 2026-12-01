import type { PortfolioData, StockLtp } from './portfolioData';
import type { ManualTransaction, SavingsGoal, TransactionOverride } from './personalFinance';
import type { StockTrade } from './stocks';
import { isLegacySmsTrade } from './legacyPortfolio';

/** Outcome of a portfolio merge (restore or legacy import). Mirrors the native `PortfolioMergeReport`. */
export interface PortfolioMergeReport {
  /** Records written; records that already existed are not counted. */
  imported: number;
  /** Records dropped because they failed validation. */
  skipped: number;
  /** Unlinked SMS trades saved unsealed until a vault key is created. */
  pending?: number;
}

const MAX_TIMESTAMP_MS = 8_640_000_000_000_000;
const SMS_TRADE_ID = /^sms-(?:trd|div)-/;

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null && !Array.isArray(value);
const idValid = (id: unknown): id is string => typeof id === 'string' && id.trim() !== '' && id.length <= 256;
const nonnegative = (n: unknown): n is number => typeof n === 'number' && Number.isFinite(n) && n >= 0;
const positive = (n: unknown): n is number => nonnegative(n) && n > 0;
const timestampValid = (n: unknown): n is number =>
  typeof n === 'number' && Number.isInteger(n) && Math.abs(n) <= MAX_TIMESTAMP_MS;

// The same checks as the native store (portfolio.rs), so both builds accept the same records.
function tradeValid(trade: StockTrade): boolean {
  return idValid(trade.id) && typeof trade.symbol === 'string' && idValid(trade.symbol) && trade.symbol.length <= 20 &&
    /^[A-Za-z0-9&._-]+$/.test(trade.symbol) && timestampValid(trade.timestampMs) && positive(trade.price) &&
    positive(trade.quantity) && nonnegative(trade.fees) &&
    Number.isFinite(trade.quantity * trade.price + trade.fees) &&
    ['BUY', 'SELL', 'DIVIDEND'].includes(trade.side) && ['NSE', 'BSE'].includes(trade.exchange);
}

const transactionValid = (entry: ManualTransaction): boolean =>
  idValid(entry.id) && !entry.id.startsWith('sms-') && positive(entry.amount) && timestampValid(entry.timestampMs) &&
  (entry.direction === 'Debit' || entry.direction === 'Credit') &&
  typeof entry.category === 'string' && entry.category.trim() !== '';

const goalValid = (goal: SavingsGoal): boolean =>
  idValid(goal.id) && typeof goal.title === 'string' && goal.title.trim() !== '' && positive(goal.targetAmount) &&
  nonnegative(goal.savedAmount);

function list(incoming: Record<string, unknown>, key: string): unknown[] {
  const value = incoming[key];
  return Array.isArray(value) ? value : [];
}

/**
 * Merges portfolio records into `current` without replacing anything that exists (same id), so merging
 * the same data twice changes nothing. Invalid entries are skipped and counted. Trades that came from an SMS
 * are owned by message ingest and ignored here. `legacy` keeps existing quotes; otherwise the newer quote wins.
 * `incoming` is untrusted (a backup or old localStorage), so every field is checked.
 */
export function mergePortfolio(
  current: PortfolioData,
  incoming: unknown,
  options: { legacy?: boolean } = {}
): { data: PortfolioData; report: PortfolioMergeReport } {
  const report: PortfolioMergeReport = { imported: 0, skipped: 0 };
  const source = isRecord(incoming) ? incoming : {};
  const data: PortfolioData = {
    ...current,
    stockTrades: [...current.stockTrades],
    stockLtp: { ...current.stockLtp },
    manualTransactions: [...current.manualTransactions],
    txnOverrides: { ...current.txnOverrides },
    savingsGoals: [...current.savingsGoals],
  };

  const mergeList = <T extends { id: string }>(
    items: T[], key: string, valid: (item: T) => boolean, prepare: (item: T) => T | null = item => item,
    ignore: (item: T) => boolean = () => false
  ) => {
    const ids = new Set(items.map(item => item.id));
    for (const raw of list(source, key)) {
      if (isRecord(raw) && ignore(raw as unknown as T)) continue;
      const item = isRecord(raw) ? prepare(raw as unknown as T) : null;
      if (!item || !valid(item)) {
        report.skipped += 1;
      } else if (!ids.has(item.id)) {
        ids.add(item.id);
        items.push(item);
        report.imported += 1;
      }
    }
  };

  mergeList(data.stockTrades, 'stockTrades', tradeValid, trade => {
    if (!options.legacy) return typeof trade.id === 'string' && SMS_TRADE_ID.test(trade.id) ? null : trade;
    if (trade.source !== 'manual' || isLegacySmsTrade(trade)) return null;
    return { ...trade, sourceBody: undefined, hidden: false };
  }, trade => !options.legacy && trade.sourceSmsId != null);
  mergeList(data.manualTransactions, 'manualTransactions', transactionValid);
  mergeList(data.savingsGoals, 'savingsGoals', goalValid);

  const quotes = source.stockLtp;
  if (isRecord(quotes)) {
    for (const [symbol, quote] of Object.entries(quotes)) {
      const price = typeof quote === 'number' ? quote : isRecord(quote) ? quote.price : undefined;
      const updatedAtMs = isRecord(quote) && typeof quote.updatedAtMs === 'number' ? quote.updatedAtMs : Date.now();
      const key = symbol.toUpperCase();
      if (!/^[A-Za-z0-9&._-]{1,20}$/.test(symbol) || !positive(price) || !timestampValid(updatedAtMs)) {
        report.skipped += 1;
      } else if (!data.stockLtp[key] || (!options.legacy && updatedAtMs >= data.stockLtp[key].updatedAtMs)) {
        const next: StockLtp = { price, updatedAtMs };
        if (data.stockLtp[key]?.price !== price || data.stockLtp[key]?.updatedAtMs !== updatedAtMs) report.imported += 1;
        data.stockLtp[key] = next;
      }
    }
  }

  const overrides = source.txnOverrides;
  if (isRecord(overrides)) {
    for (const [id, value] of Object.entries(overrides)) {
      if (!idValid(id) || !isRecord(value)) report.skipped += 1;
      else if (!(id in data.txnOverrides)) {
        data.txnOverrides[id] = value as TransactionOverride;
        report.imported += 1;
      }
    }
  }

  if (data.epfBalance == null && source.epfBalance != null) {
    if (nonnegative(source.epfBalance)) {
      data.epfBalance = source.epfBalance;
      report.imported += 1;
    } else report.skipped += 1;
  }

  if (isRecord(source.paymentMethodOverrides)) {
    const merged = { ...(source.paymentMethodOverrides as NonNullable<PortfolioData['paymentMethodOverrides']>),
      ...current.paymentMethodOverrides };
    data.paymentMethodOverrides = merged;
  }
  return { data, report };
}
