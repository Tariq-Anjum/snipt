import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import { defaultEngine } from './index.ts';
import { inboxTab } from './inboxTab.ts';
import { extractAccountDigits } from './finance.ts';
import { paymentMethods } from './paymentMethods.ts';
import { buildThreads, computeFinanceSummary } from './store.ts';
import type { RawSms } from './types.ts';

const NOW = 1_796_000_000_000;

function sms(id: number, sender: string, body: string): RawSms {
  return { id, threadId: id, timestampMs: NOW + id, sender, body, isKnownContact: false, isOutgoing: false, simSlot: 0 };
}

function analyze(sender: string, body: string) {
  return defaultEngine.analyzeMessage(sms(1, sender, body));
}

function tabOf(sender: string, body: string) {
  const message = sms(1, sender, body);
  const { senderKind, classification, transaction, otp } = defaultEngine.analyzeMessage(message);
  return inboxTab({ ...message, senderKind, classification, financeParsed: transaction, isSavedContact: false, hasOtp: otp !== null });
}

const summaryOf = (messages: RawSms[]) => computeFinanceSummary(
  buildThreads({ messages, archivedThreadIds: [], blockedSenders: [], completedReminderSmsIds: [] }),
  undefined, NOW + 1000, false);

const CARD_PAID = 'Dear Customer, Payment of INR 5,000.00 has been received on your ICICI Bank Credit Card Account #xxx1234 on 05-JUN-26.Thank you.';
const AUTOPAY_NOTICE = 'Payment of INR 199.00 towards Merchant NETFLIX to be debited from ICICI Bank Credit Card 1234, as per Standing Instruction SI1, is due on 05-Dec-26.';
const AUTOPAY_DONE = 'We have successfully processed payment of INR 199.00 to Merchant NETFLIX on your ICICI Bank Credit Card 1234.';

describe('Finance parser round 2', () => {
  it('records a card repayment as a credit to that card, not income or spend', () => {
    const txn = analyze('JD-ICICIB-S', CARD_PAID).transaction;
    assert.deepEqual([txn?.direction, txn?.amount, txn?.accountLast4, txn?.paymentMethod, txn?.kind],
      ['Credit', 5000, '1234', 'Credit Card', 'CardPayment']);
    const thanks = analyze('AD-IDFCFB-S', 'Thank you for payment of INR 1,200.00 towards your FIRST Millennia Credit Card XX7781.').transaction;
    assert.deepEqual([thanks?.direction, thanks?.accountLast4, thanks?.kind], ['Credit', '7781', 'CardPayment']);
    const summary = summaryOf([sms(1, 'JD-ICICIB-S', CARD_PAID)]);
    assert.equal(summary.transactions.length, 1);
    assert.deepEqual([summary.totalCredits, summary.totalDebits], [0, 0]);
    assert.equal(analyze('AX-BSESDL-S', 'Dear Customer, payment against CA NO. 150331229 of Rs. 1840.5 / has been received, subject to realization.').transaction, null);
  });

  it('counts an executed autopay once and turns the pre-debit notice into a reminder', () => {
    assert.equal(analyze('BP-ICICIT-S', AUTOPAY_NOTICE).transaction, null);
    const reminder = analyze('BP-ICICIT-S', AUTOPAY_NOTICE).reminder;
    assert.deepEqual([reminder?.kind, reminder?.amount, reminder?.dateText, reminder?.reference], ['BillDue', 199, '05-Dec-26', '1234']);
    const done = analyze('BP-ICICIT-S', AUTOPAY_DONE).transaction;
    assert.deepEqual([done?.direction, done?.amount, done?.accountLast4, done?.merchantOrVpa, done?.paymentMethod],
      ['Debit', 199, '1234', 'NETFLIX', 'Credit Card']);
    assert.equal(summaryOf([sms(1, 'BP-ICICIT-S', AUTOPAY_NOTICE), sms(2, 'BP-ICICIT-S', AUTOPAY_DONE)]).totalDebits, 199);
  });

  it('handles debits that never say debited, and keeps OTP messages out', () => {
    const wallet = analyze('VK-ZOMATO-S', 'Payment of Rs. 84.00 from Zomato Money Balance is successful.').transaction;
    assert.deepEqual([wallet?.direction, wallet?.amount], ['Debit', 84]);
    const used = analyze('BP-ICICIT-S', 'Dear Customer, your transaction of Rs 1,799.00 using ICICI Bank Credit Card XX5566 at AMAZON has been completed.').transaction;
    assert.deepEqual([used?.direction, used?.accountLast4], ['Debit', '5566']);
    assert.equal(analyze('BP-ICICIT-S', 'OTP for your transaction of Rs 1,799.00 using ICICI Bank Credit Card XX5566 is 884412').transaction, null);
    assert.equal(analyze('BP-ICICIT-S', 'Dear Customer, your transaction of Rs 1,799.00 using ICICI Bank Credit Card XX5566 was declined.').transaction, null);
  });

  it('turns unpaid-bill, statement and EMI notices into reminders with amount and date', () => {
    const unpaid = analyze('AD-IDFCFB-S', 'we have still NOT received your FIRST Millennia Credit Card bill payment. Total Due: Rs 4,200, Minimum Due: Rs 210.');
    assert.equal(unpaid.transaction, null);
    assert.deepEqual([unpaid.reminder?.amount, unpaid.reminder?.dateText], [4200, null]);
    const statement = analyze('JD-ICICIB-S', 'Pay Total Amount Due of Rs 18,440.00 or Minimum Amount Due of Rs 922.00 by 05-Oct-26 towards ICICI Bank Credit Card XX2231.');
    assert.equal(statement.transaction, null);
    assert.deepEqual([statement.reminder?.amount, statement.reminder?.dateText, statement.reminder?.reference], [18440, '05-Oct-26', '2231']);
    const emi = analyze('JD-ICICIB-S', 'EMI of Rs 7,250 for ICICI Bank Personal Loan XX9012 is due on 03-Dec-26.');
    assert.deepEqual([emi.transaction, emi.reminder?.amount, emi.reminder?.dateText], [null, 7250, '03-Dec-26']);
  });

  it('keeps own-money movements in the ledger but out of spend', () => {
    const fastag = analyze('JD-ICICIB-S', 'Recharge of Rs. 500.00 for ICICI Bank FASTag linked veh. no. KA01AB1234 is processed on 12-Nov-26. Balance is Rs. 640.00.').transaction;
    assert.deepEqual([fastag?.direction, fastag?.kind, fastag?.accountLast4, fastag?.availableBalance], ['Debit', 'Transfer', null, null]);
    const bill = analyze('JD-ICICIT-S', 'ICICI Bank Acc XX903 debited Rs. 15,000.00 on 05-Oct-26 InfoBIL*INFT*001234567890.Avl Bal Rs. 41,233.40.To dispute call 18002662').transaction;
    assert.deepEqual([bill?.direction, bill?.amount, bill?.accountLast4, bill?.kind, bill?.merchantOrVpa], ['Debit', 15000, '903', 'Transfer', 'Bill payment']);
    const summary = summaryOf([sms(1, 'JD-ICICIT-S', 'ICICI Bank Acc XX903 debited Rs. 15,000.00 on 05-Oct-26 InfoBIL*INFT*001234567890.Avl Bal Rs. 41,233.40.')]);
    assert.equal(summary.totalDebits, 0);
    assert.equal(summary.accountBalances[0]?.balance, 41233.4);
  });
});

describe('Account identity', () => {
  const CARD_STYLES = [
    'ICICI Bank Credit Card XX1234 debited for INR 76.00 on 22-Nov-26 for MART.',
    'Dear Customer, Payment of INR 100.00 has been received on your ICICI Bank Credit Card Account #xxx1234 on 05-JUN-26.',
    'Your ICICI Bank Credit Card 1234 bill due by 15 June. Total due Rs 3,300. Avl Limit: INR 20,000.00',
  ];

  it('reads the same card from every mask style', () => {
    assert.deepEqual(CARD_STYLES.map(body => extractAccountDigits(body)), ['1234', '1234', '1234']);
    assert.equal(extractAccountDigits('Rs 10 debited from a/c XX123'), '123');
    assert.equal(extractAccountDigits('Rs 10 debited. Card no. XX1234 at MART'), '1234');
  });

  it('merges one card across mask styles and never merges it with a 3-digit savings account', () => {
    const messages = [
      ...CARD_STYLES.map((body, i) => sms(i + 1, 'JD-ICICIB-S', body)),
      sms(10, 'JD-ICICIT-S', 'ICICI Bank Acct XX234 credited with Rs 4,000.00 on 30-Nov-26. Avl Bal Rs 6,000.00.'),
      sms(11, 'JD-ICICIT-S', 'ICICI Bank Acct XX234 debited Rs. 100.00 on 01-Dec-26. Avl Bal Rs. 5,900.00.'),
    ].map(raw => defaultEngine.analyzeMessage(raw));
    const methods = paymentMethods(messages);
    const cards = methods.filter(m => m.kind === 'creditCard');
    const accounts = methods.filter(m => m.kind === 'account');
    assert.equal(cards.length, 1);
    assert.equal(cards[0].lastDigits, '1234');
    assert.equal(cards[0].dueDay, 15);
    assert.equal(accounts.length, 1);
    assert.equal(accounts[0].lastDigits, '234');
    assert.equal(accounts[0].latestBalance, 5900);
    assert.notEqual(cards[0].id, accounts[0].id);
  });

  it('keeps wallets apart from bank accounts and takes the FASTag balance', () => {
    const methods = paymentMethods([
      sms(1, 'JD-ICICIB-S', 'Recharge of Rs. 500.00 for ICICI Bank FASTag linked veh. no. KA01AB1234 is processed on 12-Nov-26. Balance is Rs. 640.00.'),
    ].map(raw => defaultEngine.analyzeMessage(raw)));
    assert.deepEqual(methods.map(m => [m.kind, m.latestBalance]), [['wallet', 640]]);
  });

  it('sorts the new service and finance shapes into the right tabs', () => {
    assert.equal(tabOf('AD-VOLTAS-P', 'Service Update: Authorised Service partner will visit on 04-Dec-26.'), 'Transactions');
    assert.equal(tabOf('VM-PLUXEE-P', 'Your Pluxee card XX7788 will expire on 28-02-2027.'), 'Banking');
    assert.equal(tabOf('VM-LIFSTL-P', 'Thanks for shopping at Lifestyle! Get 20% off on your next purchase. Use code THANKS20.'), 'Promotion');
    assert.equal(tabOf('AD-ZOMATO-S', 'Welcome to Zomato. Avail your welcome coupon of Rs 100 on your first order from the app.'), 'Promotion');
    assert.equal(tabOf('VM-BLINKT-T', 'Please share 4821 OTP with our delivery partner to receive your order.'), 'OTP');
  });
});
