import { call } from './core';
import type {
  AppSettings,
  BudgetLimits,
  BudgetPeriod,
  BudgetPlannerSummary,
  CleanupBucketId,
  FinanceSummary,
  PaymentCycleConfig,
  WeeklyScanReport,
} from './types';

export const financeSummary = (onlyActiveCycle: boolean): Promise<FinanceSummary> =>
  call('finance_summary', { onlyActiveCycle });

export const budgetStats = (onlyActiveCycle: boolean): Promise<BudgetPlannerSummary> =>
  call('budget_stats', { onlyActiveCycle });

export const getSettings = (): Promise<AppSettings> => call('get_settings');

export const setCycle = (config: PaymentCycleConfig): Promise<PaymentCycleConfig> =>
  call('set_cycle', { config });

export const setBudget = (limits: BudgetLimits): Promise<BudgetLimits> =>
  call('set_budget', { limits });

export const setBudgetPeriod = (period: BudgetPeriod): Promise<BudgetPeriod> =>
  call('set_budget_period', { period });

export const weeklyScan = (): Promise<WeeklyScanReport> => call('weekly_scan');

export const applyCleanup = (buckets: CleanupBucketId[]): Promise<number> =>
  call('apply_cleanup', { buckets });

export const portfolioData = (includeVaulted = false): Promise<import('../engine/portfolioData').PortfolioData> =>
  call('portfolio_data', { includeVaulted });

export const updatePortfolioData = (change: import('../engine/portfolioData').PortfolioChange): Promise<void> =>
  call('update_portfolio_data', { change });

/**
 * One-time move of the portfolio the UI kept in localStorage into the database. `json` is a
 * `PortfolioData`-shaped JSON text (see `collectLegacyPortfolio`). Idempotent merge: existing records win,
 * invalid entries are skipped and counted.
 */
export const importLegacyPortfolio = (json: string): Promise<import('../engine/portfolioMerge').PortfolioMergeReport> =>
  call('import_legacy_portfolio', { json });

export const stockPortfolio = (): Promise<import('../engine/stocks').PortfolioSummary> =>
  call('stock_portfolio');

export const paymentMethods = (): Promise<import('../engine/paymentMethods').PaymentMethodDetails[]> =>
  call('payment_methods');

export const setPaymentMethodOverride = (
  id: string,
  value: import('../engine/paymentMethods').PaymentMethodOverride | null
): Promise<void> => call('set_payment_method_override', { id, value });
