import { defaultEngine, inboxTab } from '../engine';
import type { PaymentMethodOverride } from '../engine/paymentMethods';
import type { RawSms } from '../engine/types';
import { parseStockSms } from '../engine/stocks';
import type { PortfolioChange, PortfolioData } from '../engine/portfolioData';

let data: PortfolioData = {
  stockTrades: [],
  stockLtp: {},
  manualTransactions: [],
  savingsGoals: [],
  txnOverrides: {},
  epfBalance: null,
};

export function devPortfolio(messages: RawSms[]): PortfolioData {
  const parsed = messages.flatMap(sms => {
    if (sms.isOutgoing || sms.isKnownContact) return [];
    const trade = parseStockSms(sms.sender, sms.body, sms.timestampMs, sms.id);
    if (!trade || sms.body.toLowerCase().includes('folio')) return [];
    const { senderKind, classification, transaction, otp } = defaultEngine.analyzeMessage(sms);
    if (inboxTab({ ...sms, senderKind, classification, financeParsed: transaction,
      isSavedContact: sms.isKnownContact, hasOtp: otp !== null }) !== 'Trading') return [];
    if (trade.side === 'DIVIDEND' && !/\b(?:credited|paid|received)\b/i.test(sms.body)) return [];
    return [trade];
  });
  return { ...data, stockTrades: [...data.stockTrades, ...parsed].sort((a, b) => a.timestampMs - b.timestampMs) };
}

function put<T extends { id: string }>(items: T[], value: T): T[] {
  return [value, ...items.filter(item => item.id !== value.id)];
}

export function updateDevPortfolio(change: PortfolioChange): void {
  switch (change.kind) {
    case 'saveTrade': data.stockTrades = put(data.stockTrades, change.trade); break;
    case 'deleteTrade': data.stockTrades = data.stockTrades.filter(row => row.id !== change.id); break;
    case 'setPrice':
      data.stockLtp[change.symbol.toUpperCase()] = { price: change.price, updatedAtMs: Date.now() };
      break;
    case 'saveTransaction': data.manualTransactions = put(data.manualTransactions, change.transaction); break;
    case 'deleteTransaction':
      data.manualTransactions = data.manualTransactions.filter(row => row.id !== change.id);
      delete data.txnOverrides[change.id];
      break;
    case 'setOverride':
      if (change.value) data.txnOverrides = { ...data.txnOverrides, [change.id]: change.value };
      else delete data.txnOverrides[change.id];
      break;
    case 'saveGoal': data.savingsGoals = put(data.savingsGoals, change.goal); break;
    case 'deleteGoal': data.savingsGoals = data.savingsGoals.filter(row => row.id !== change.id); break;
    case 'setEpf': data.epfBalance = change.balance; break;
  }
}

export function restoreDevPortfolio(portfolio: PortfolioData): void {
  data = { ...portfolio, stockTrades: portfolio.stockTrades.filter(trade => trade.sourceSmsId == null) };
}

export function setDevPaymentOverride(id: string, value: PaymentMethodOverride | null): void {
  const overrides = data.paymentMethodOverrides ?? {};
  if (value) data.paymentMethodOverrides = { ...overrides, [id]: value };
  else delete overrides[id];
}
