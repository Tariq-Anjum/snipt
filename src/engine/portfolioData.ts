import type { ManualTransaction, SavingsGoal, TransactionOverride } from './personalFinance';
import type { PaymentMethodOverride } from './paymentMethods';
import type { StockTrade } from './stocks';

export interface StockLtp {
  price: number;
  updatedAtMs: number;
}

export interface PortfolioData {
  stockTrades: StockTrade[];
  stockLtp: Record<string, StockLtp>;
  manualTransactions: ManualTransaction[];
  txnOverrides: Record<string, TransactionOverride>;
  savingsGoals: SavingsGoal[];
  epfBalance: number | null;
  paymentMethodOverrides?: Record<string, PaymentMethodOverride>;
}

export type PortfolioChange =
  | { kind: 'saveTrade'; trade: StockTrade }
  | { kind: 'deleteTrade'; id: string }
  /** Hide (or show again) a trade the SMS parser created; ingest keeps it hidden. */
  | { kind: 'hideTrade'; id: string; hidden: boolean }
  | { kind: 'setPrice'; symbol: string; price: number }
  | { kind: 'saveTransaction'; transaction: ManualTransaction }
  | { kind: 'deleteTransaction'; id: string }
  | { kind: 'setOverride'; id: string; value: TransactionOverride | null }
  | { kind: 'saveGoal'; goal: SavingsGoal }
  | { kind: 'deleteGoal'; id: string }
  | { kind: 'setEpf'; balance: number };
