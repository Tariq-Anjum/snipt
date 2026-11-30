import { useCallback, useEffect, useRef, useState } from 'react';
import { importLegacyPortfolio, portfolioData, updatePortfolioData } from '../api';
import { runLegacyPortfolioImport } from '../engine/legacyPortfolio';
import type { PortfolioChange, PortfolioData } from '../engine/portfolioData';

const EMPTY: PortfolioData = {
  stockTrades: [],
  stockLtp: {},
  manualTransactions: [],
  txnOverrides: {},
  savingsGoals: [],
  epfBalance: null,
};

/**
 * Stock trades, manual transactions, overrides, goals and EPF live in the core's database (native: SQLite,
 * dev browser: the in-page store). The first run after the upgrade moves the old localStorage copy over once;
 * the old SMS text is cleared after the import succeeds.
 */
export function usePortfolio(version: number, onError: (message: string) => void) {
  const [data, setData] = useState<PortfolioData>(EMPTY);
  const [loaded, setLoaded] = useState(false);
  const migration = useRef<Promise<void> | undefined>(undefined);
  const request = useRef(0);

  const refresh = useCallback(async () => {
    const id = ++request.current;
    migration.current ??= runLegacyPortfolioImport(window.localStorage, importLegacyPortfolio).then((report) => {
      if (report && report.skipped > 0) onError(`Moved your saved portfolio. ${report.skipped} damaged entries were skipped.`);
    }).catch(() => {
      // The done flag is only set after a successful import, so the next start tries again.
      onError('Could not finish moving and cleaning up your older portfolio. Snipt will retry the next time it opens.');
    });
    await migration.current;
    const next = await portfolioData();
    if (id === request.current) {
      setData(next);
      setLoaded(true);
    }
  }, [onError]);

  useEffect(() => {
    refresh().catch(() => {});
  }, [refresh, version]);

  const change = useCallback(async (change: PortfolioChange) => {
    if (change.kind === 'setEpf') setData((current) => ({ ...current, epfBalance: change.balance }));
    try {
      await updatePortfolioData(change);
      if (change.kind !== 'setEpf') await refresh();
    } catch (error) {
      onError(error instanceof Error ? error.message : 'Could not save this change.');
      await refresh().catch(() => {});
    }
  }, [refresh, onError]);

  const invalidateStocks = useCallback(() => {
    request.current += 1;
    setData((current) => ({ ...current, stockTrades: [] }));
  }, []);

  return { data, loaded, change, invalidateStocks };
}
