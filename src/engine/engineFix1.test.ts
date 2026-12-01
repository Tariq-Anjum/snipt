import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import { defaultEngine } from './index.ts';
import { inboxTab } from './inboxTab.ts';
import { extractOtp } from './otp.ts';
import { extractAccountDigits } from './finance.ts';
import { buildThreads, latestInboxTab } from './store.ts';
import { computeStockPortfolio, parseStockSms, type StockTrade } from './stocks.ts';
import { mergePortfolio } from './portfolioMerge.ts';
import { cleanLegacyTrades, collectLegacyPortfolio, LEGACY_PORTFOLIO_DONE_KEY, LEGACY_PORTFOLIO_KEYS, runLegacyPortfolioImport } from './legacyPortfolio.ts';
import type { PortfolioData } from './portfolioData.ts';
import type { RawSms } from './types.ts';

const NOW = 1_796_000_000_000;
const DAY = 86_400_000;

function sms(sender: string, body: string, extra: Partial<RawSms> = {}): RawSms {
  return { id: 1, threadId: 1, timestampMs: NOW, sender, body, isKnownContact: false, isOutgoing: false, simSlot: 0, ...extra };
}

function tabOf(sender: string, body: string): string {
  const message = sms(sender, body);
  const { senderKind, classification, transaction, otp } = defaultEngine.analyzeMessage(message);
  return inboxTab({ ...message, senderKind, classification, financeParsed: transaction,
    isSavedContact: false, hasOtp: otp !== null });
}

describe('Inbox tab precedence', () => {
  it('keeps confirmed events when promotional wording is appended', () => {
    assert.equal(tabOf('AD-AMAZON-S', 'Your order #4412 has been delivered. Shop now and get 20% off on your next order!'), 'Transactions');
    assert.equal(tabOf('VM-NYKAAF-S', 'Congrats! 250 reward points credited to your account. Apply now for the Nykaa card.'), 'Loyalty');
    assert.equal(tabOf('AD-HDFCBK-S', 'Txn of Rs 899 on HDFC Bank Credit Card xx4521 at NETFLIX has failed. Apply now for a higher limit.'), 'Banking');
    assert.equal(tabOf('VM-ZERODHA-S', 'Trade executed: Bought 10 shares of INFY @ 1,845.50 on NSE. Know more about our offers.'), 'Trading');
    assert.equal(tabOf('JD-IRCTCI-S', 'PNR 4412739088 TRAIN 12951 CNF. Download app for live status.'), 'Transactions');
  });

  it('sends cashback and points credited to Loyalty, but refunds and reversals to Banking', () => {
    assert.equal(tabOf('AX-PAYTMB-S', 'Cashback of Rs 25 credited to your Paytm wallet for your recharge.'), 'Loyalty');
    assert.equal(tabOf('VK-HDFCBK-S', 'Rs 125 refunded to your HDFC a/c XX4417 against a reversed UPI payment.'), 'Banking');
  });

  it('keeps bank and wallet promos out of Banking unless money moved', () => {
    assert.equal(tabOf('AX-PAYTMB-S', 'Pay your electricity bill via Paytm UPI and get Rs 100 cashback. Use code POWER100. T&C apply.'), 'Promotion');
    assert.equal(tabOf('VM-AXISBK-S', 'Open an Axis Bank savings account in 5 minutes with video KYC and get a free debit card!'), 'Promotion');
    assert.equal(tabOf('AD-PHONPE-S', 'Recharge now on PhonePe and get assured cashback up to Rs 50 on your UPI payment.'), 'Promotion');
    assert.equal(tabOf('AX-ICICIB-S', 'Rs 1,200 spent on ICICI Bank Credit Card XX3321 at BIGBASKET. Get 5% cashback on your next purchase. T&C apply.'), 'Banking');
  });

  it('matches multi-digit PNR, ticket and order numbers and delivery phrasing', () => {
    assert.equal(tabOf('JD-IRCTCI-S', 'PNR 4412739088 TRAIN 12951 DT 05-12-26 SL CNF S4 32. Chart prepared.'), 'Transactions');
    assert.equal(tabOf('AD-AMAZON-S', 'Order #4412839 confirmed: Prestige Pressure Cooker. Arriving Thursday.'), 'Transactions');
    assert.equal(tabOf('VM-FLPKRT-S', 'Your Flipkart order for boAt Airdopes has been shipped.'), 'Transactions');
    assert.equal(tabOf('JM-APOLLO-S', 'Your appointment with Dr. Mehta is confirmed for 02 Dec 2026, 11:30 AM.'), 'Transactions');
    assert.equal(tabOf('AD-MEESHO-S', 'Your cart is waiting! Complete your order now.'), 'Promotion');
  });

  it('follows the newest incoming message, never the user\'s own reply', () => {
    const incoming = sms('AX-TESTBK-T', 'INR 50 credited to A/c XX1024.', { id: 1, timestampMs: NOW });
    const reply = sms('AX-TESTBK-T', 'Your OTP is 123456, forwarding it', { id: 2, timestampMs: NOW + 1000, isOutgoing: true });
    const [thread] = buildThreads({ messages: [incoming, reply], archivedThreadIds: [], blockedSenders: [], completedReminderSmsIds: [] });
    assert.equal(latestInboxTab(thread), 'Banking');
  });
});

describe('OTP phrasing', () => {
  const code = (body: string) => extractOtp(body, { type: 'Alphanumeric', value: 'TEST' })?.code ?? null;
  it('reads the code-first and bare-code phrasings', () => {
    assert.equal(code('Use 482913 to log in to your Paytm account. Do not share with anyone.'), '482913');
    assert.equal(code('Your Uber code is 3391. Never share this code with anyone.'), '3391');
    assert.equal(code('Your One Time Password (OTP) for transaction of Rs 1,200 at Amazon is 662314.'), '662314');
    assert.equal(code('Your PhonePe verification PIN is 5531.'), '5531');
  });
  it('does not take promo codes or amounts', () => {
    assert.equal(code('Your coupon code is 3391. Apply it at checkout.'), null);
    assert.equal(code('Use 5000 reward points to confirm the booking'), null);
    assert.equal(code('Use code SAVE20 to get 20% off'), null);
  });
});

describe('Account masks need context', () => {
  const cases: [string, string | null][] = [
    ['Rs 500 debited. Ref XX987654321', null],
    ['Ref No XXXX5678 for your order', null],
    ['Aadhaar XXXX XXXX 1234 linked', null],
    ['Pack of 2 x 500 delivered', null],
    ['offer ending 2026', null],
    ['debited from xx3628', '3628'],
    ['A/c no. XXXXXXX123 debited', '123'],
    ['Card no. XX1234', '1234'],
    ['HDFC Bank Debit Card ending 4417', '4417'],
    ['credited to ending 123.', '123'],
    ['a/c *123 credited', '123'],
    ['A/c ...123 credited', '123'],
    ['ac x123 debited', '123'],
    ['****123 debited', '123'],
  ];
  for (const [body, want] of cases) {
    it(body, () => assert.equal(extractAccountDigits(body), want));
  }
  it('does not invent an account from a reference number', () => {
    const parsed = defaultEngine.analyzeMessage(sms('JD-HDFCBK-S', 'Rs 500 debited. Ref XX987654321'));
    assert.equal(parsed.transaction?.accountLast4 ?? null, null);
  });
});

describe('Stock parsing guards', () => {
  const parse = (body: string) => parseStockSms('AX-ZERODHA-T', body, NOW, 7);
  it('ignores rejected, cancelled, pending and marketing alerts', () => {
    assert.equal(parse('Your order to BUY 10 shares of INFY @ 1845.00 on NSE has been REJECTED.'), null);
    assert.equal(parse('Order cancelled: SELL 5 shares of TCS at Rs 3900'), null);
    assert.equal(parse('Reminder: you can buy 10 shares of ITC at Rs 450 with Zerodha today'), null);
    assert.equal(parse('Buy 3 shares of RELIANCE at 2500 is pending in your account'), null);
  });
  it('does not turn prose into a symbol', () => {
    assert.equal(parse('You bought 5 shares in your demat at Rs 250'), null);
    assert.equal(parse('Dividend of Rs 120.50 credited for the year to your account'), null);
  });
  it('still parses executed trades', () => {
    const trade = parse('NSE trade executed: BOUGHT 3 shares of HDFCBANK at INR 1450.50 via Upstox.');
    assert.equal(trade?.symbol, 'HDFCBANK');
    assert.equal(trade?.quantity, 3);
  });
});

describe('FIFO realized gains per lot', () => {
  const trade = (id: string, side: 'BUY' | 'SELL', quantity: number, price: number, fees: number, ageDays: number): StockTrade => ({
    id, symbol: 'SPAN', exchange: 'NSE', side, quantity, price, fees, timestampMs: NOW - ageDays * DAY, source: 'manual',
  });
  it('splits one sale across a long-term and a short-term lot', () => {
    const summary = computeStockPortfolio([
      trade('a', 'BUY', 10, 100, 10, 400), trade('b', 'BUY', 10, 120, 10, 30), trade('c', 'SELL', 20, 150, 20, 0),
    ], {});
    assert.equal(summary.realizedEvents.length, 2);
    assert.equal(summary.ltcgGains, 480);
    assert.equal(summary.stcgGains, 280);
    assert.equal(summary.totalRealizedPnl, 760);
    const long = summary.realizedEvents.find(event => event.isLongTerm);
    assert.deepEqual([long?.quantity, long?.costBasisPerShare], [10, 101]);
  });
  it('leaves hidden trades out of the portfolio', () => {
    const summary = computeStockPortfolio([{ ...trade('h', 'BUY', 5, 50, 0, 10), hidden: true }], {});
    assert.equal(summary.holdings.length, 0);
  });
});

const empty = (): PortfolioData => ({ stockTrades: [], stockLtp: {}, manualTransactions: [], txnOverrides: {}, savingsGoals: [], epfBalance: null });

describe('Portfolio merge', () => {
  const goal = (id: string, title: string) => ({ id, title, nickname: title, targetAmount: 2000, savedAmount: 10,
    startDateIso: '2026-12-01', targetDateIso: '2027-02-01' });
  it('keeps what exists, adds what is new, skips invalid entries and is repeatable', () => {
    const current: PortfolioData = { ...empty(), savingsGoals: [goal('g-1', 'Added after the backup')] };
    const incoming = { savingsGoals: [goal('g-1', 'From the backup'), goal('g-2', 'Trip'), goal('g-3', ' ')],
      manualTransactions: [{ id: 'm-1', direction: 'Debit', amount: 0, category: 'Food', note: '', timestampMs: NOW }],
      epfBalance: 5000 };
    const first = mergePortfolio(current, incoming);
    assert.deepEqual(first.data.savingsGoals.map(item => [item.id, item.title]),
      [['g-1', 'Added after the backup'], ['g-2', 'Trip']]);
    assert.deepEqual(first.report, { imported: 2, skipped: 2 });
    const again = mergePortfolio(first.data, incoming);
    assert.deepEqual(again.report, { imported: 0, skipped: 2 });
  });
  it('imports only manual legacy trades and keeps existing quotes', () => {
    const current: PortfolioData = { ...empty(), stockLtp: { INFY: { price: 2000, updatedAtMs: 5 } } };
    const incoming = {
      stockTrades: [
        { id: 'st-100', symbol: 'TCS', exchange: 'NSE', side: 'BUY', quantity: 2, price: 3500, fees: 10, timestampMs: NOW, source: 'sms', sourceSmsId: 77 },
        { id: 'trd-100', symbol: 'TCS', exchange: 'NSE', side: 'BUY', quantity: 2, price: 3500, fees: 10, timestampMs: NOW, source: 'manual' },
        { id: 'sms-trd-3-INFY', symbol: 'INFY', exchange: 'NSE', side: 'BUY', quantity: 1, price: 1500, fees: 0, timestampMs: NOW, source: 'sms' },
        { id: 'st-bad', symbol: 'NOT OK', exchange: 'NSE', side: 'BUY', quantity: 1, price: 10, fees: 0, timestampMs: NOW, source: 'manual' },
      ],
      stockLtp: { INFY: 1900, TCS: 3600 },
    };
    const { data, report } = mergePortfolio(current, incoming, { legacy: true });
    assert.equal(data.stockTrades.length, 1);
    assert.equal(data.stockTrades[0].id, 'trd-100');
    assert.equal(data.stockLtp.INFY.price, 2000);
    assert.equal(data.stockLtp.TCS.price, 3600);
    assert.deepEqual(report, { imported: 2, skipped: 3 });
  });
});

describe('Legacy localStorage import', () => {
  const storage = (items: Record<string, string>) => ({
    getItem: (key: string) => items[key] ?? null,
    setItem: (key: string, value: string) => { items[key] = value; },
    removeItem: (key: string) => { delete items[key]; },
  });
  it('collects real entries and drops demo data', () => {
    const json = collectLegacyPortfolio(storage({
      'snipt-manual-txns-v1': JSON.stringify([{ id: 'm-1', direction: 'Debit', amount: 40, category: 'Food', note: 'Tea', timestampMs: NOW }]),
      'snipt-savings-goals-v1': JSON.stringify([{ id: 'goal-vacation', title: 'Family Holiday', nickname: 'Vacation', targetAmount: 100000,
        savedAmount: 28000, startDateIso: '2026-09-01', targetDateIso: '2027-04-01' }]),
      'snipt-epf-balance-v1': '42000',
    }));
    const parsed = JSON.parse(json ?? 'null');
    assert.equal(parsed.manualTransactions.length, 1);
    assert.equal(parsed.savingsGoals.length, 0);
    assert.equal(parsed.epfBalance, 42000);
    assert.equal(collectLegacyPortfolio(storage({})), null);
  });
  const key = LEGACY_PORTFOLIO_KEYS.trades;
  const trades = [
    { id: 'sms-trd-4-INFY', sourceBody: 'broker alert one' },
    { id: 'old-id', sourceSmsId: 5, sourceBody: 'broker alert two' },
    { id: 'manual', sourceBody: 'pasted broker alert' },
  ];
  it('removes SMS text after import and from an already imported copy', async () => {
    const saved = JSON.stringify([...trades, { source: 'sms' }, { rawSmsHash: 'hash' }, { sourceMessageId: 6 }]);
    const items = { [key]: saved };
    const report = { imported: 1, skipped: 2 };
    assert.deepEqual(await runLegacyPortfolioImport(storage(items), async () => {
      assert.equal(items[key], saved);
      return report;
    }), report);
    const scrubbed = [{ id: trades[2].id }];
    assert.deepEqual(JSON.parse(items[key]), scrubbed);
    items[key] = saved;
    const importAgain = async () => { throw new Error('already imported'); };
    assert.equal(await runLegacyPortfolioImport(storage(items), importAgain), null);
    assert.deepEqual(JSON.parse(items[key]), scrubbed);
  });

  it('removes matching records for a committed vault move without touching other trades', () => {
    const items: Record<string, string> = { [key]: JSON.stringify(trades) };
    cleanLegacyTrades(storage(items), [4, 5]);
    assert.deepEqual(JSON.parse(items[key]), trades);
    items[LEGACY_PORTFOLIO_DONE_KEY] = new Date(NOW).toISOString();
    cleanLegacyTrades(storage(items), [4, 5]);
    assert.deepEqual(JSON.parse(items[key]), [trades[2]]);
    cleanLegacyTrades(storage(items), [4, 5]);
    assert.deepEqual(JSON.parse(items[key]), [trades[2]]);
  });

  it('runs once and retries after a failure', async () => {
    const items: Record<string, string> = { [key]: JSON.stringify(trades) };
    let calls = 0;
    const failing = async () => { calls += 1; throw new Error('db busy'); };
    await assert.rejects(runLegacyPortfolioImport(storage(items), failing));
    assert.equal(items[LEGACY_PORTFOLIO_DONE_KEY], undefined);
    assert.deepEqual(JSON.parse(items[key]), trades);
    const report = await runLegacyPortfolioImport(storage(items), async () => { calls += 1; return { imported: 1, skipped: 0 }; });
    assert.deepEqual(report, { imported: 1, skipped: 0 });
    assert.equal(await runLegacyPortfolioImport(storage(items), failing), null);
    assert.equal(calls, 2);
  });
});
