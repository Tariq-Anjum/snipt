import assert from 'node:assert/strict';
import { test } from 'node:test';
import { otpTabExpires } from './inboxTiming';
import { temporaryInboxTab } from './temporaryInboxTab';
import type { Classification, SenderKind } from './types';

const business: SenderKind = { type: 'DltHeader', prefix: 'AD', entity: 'SHOP', suffix: 'Service' };
const classification: Classification = { category: 'Priority', confidence: 1, scores: [0, 0, 0, 1, 0], reason: 'service_rule' };
const input = (body: string) => ({ sender: 'AD-SHOP-S', senderKind: business, classification, body, isSavedContact: false, hasOtp: false });

test('legacy routing keeps sensitive codes and account activity ahead of promotions', () => {
  assert.equal(temporaryInboxTab({ ...input('Order confirmed'), isSavedContact: true, hasOtp: true }), 'OTP');
  assert.equal(temporaryInboxTab({ ...input('Order confirmed'), isSavedContact: true }), 'Personal');
  assert.equal(temporaryInboxTab(input('Demat shares credited to your account')), 'Trading');
  assert.equal(temporaryInboxTab(input('Rs 400 debited from account')), 'Banking');
  assert.equal(temporaryInboxTab(input('Your points have been credited')), 'Loyalty');
  assert.equal(temporaryInboxTab(input('Shop now and earn up to 50 points')), 'Promotion');
  assert.equal(temporaryInboxTab(input('Your delivery is on its way')), 'Transactions');
});

test('OTP visibility has a single 15-minute deadline', () => {
  assert.equal(otpTabExpires(0), 0);
  assert.equal(otpTabExpires(1_000_000), 1_900_000);
});
