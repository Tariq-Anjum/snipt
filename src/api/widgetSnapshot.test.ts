import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { BudgetPlannerSummary } from '../engine/budget.ts';
import type { SavedContact } from '../engine/contacts.ts';
import type { ThreadRow } from './types.ts';
import { buildWidgetSnapshot, paletteAccent, savedContactsMirror } from './widgetSnapshot.ts';

function makeThread(over: Partial<ThreadRow>): ThreadRow {
  return {
    threadId: 1,
    sender: '+91 98450 12345',
    displayName: '+91 98450 12345',
    senderKind: { type: 'PhoneNumber' },
    latestTs: 1_700_000_000_000,
    latestMessageId: 101,
    classification: { category: 'Personal', confidence: 0.9, scores: [0.9, 0, 0, 0, 0], reason: 'contact_or_outgoing' },
    unreadCount: 1,
    hasStarred: false,
    isArchived: false,
    isBlocked: false,
    simSlot: 0,
    isRcsCapable: false,
    messageCount: 1,
    preview: 'Hello there',
    previewIsOutgoing: false,
    latestHasOtp: false,
    latestTransaction: null,
    latestReminder: null,
    ...over,
  };
}

const contacts: SavedContact[] = [
  { id: 'c1', name: 'Aarav Mehta', phone: '+91 98450 12345', normalizedPhone: '9845012345' },
];

const budget: BudgetPlannerSummary = {
  totalBudget: 20000,
  totalSpent: 12400,
  totalRemaining: 7600,
  overallPercentUsed: 62,
  overallStatus: 'On track',
  categories: [
    { category: 'Food & Dining', limit: 6000, spent: 4100, remaining: 1900, percentUsed: 68, transactionCount: 4, status: 'On track', byMethod: { UPI: 4100, 'Credit Card': 0, 'Savings Account': 0 } },
    { category: 'Shopping & Retail', limit: 4000, spent: 3600, remaining: 400, percentUsed: 90, transactionCount: 2, status: 'Near limit', byMethod: { UPI: 0, 'Credit Card': 3600, 'Savings Account': 0 } },
    { category: 'Bills & Utilities', limit: 4000, spent: 1200, remaining: 2800, percentUsed: 30, transactionCount: 1, status: 'On track', byMethod: { UPI: 1200, 'Credit Card': 0, 'Savings Account': 0 } },
    { category: 'Transport & Travel', limit: 6000, spent: 500, remaining: 5500, percentUsed: 8, transactionCount: 1, status: 'On track', byMethod: { UPI: 500, 'Credit Card': 0, 'Savings Account': 0 } },
  ],
};

const now = new Date(2026, 11, 23, 12, 0, 0).getTime(); // Dec 23 -> 9 days left incl today

test('buildWidgetSnapshot produces v2 snapshot, masks OTPs, and resolves contact names', () => {
    const otpThread = makeThread({
      threadId: 2,
      latestMessageId: 202,
      sender: 'VM-AMAZON',
      displayName: 'Amazon',
      senderKind: { type: 'DltHeader', prefix: 'VM', entity: 'AMAZON', suffix: 'Service' },
      classification: { category: 'Priority', confidence: 0.95, scores: [0, 0, 0, 0.95, 0], reason: 'otp_or_reminder' },
      preview: 'Your code is 849201 for login',
      latestHasOtp: true,
    });
    const personal = makeThread({ threadId: 10, latestMessageId: 1000, unreadCount: 1 });
    const snap = buildWidgetSnapshot({
      allThreads: [otpThread, personal],
      tabThreads: { Personal: [personal], OTP: [otpThread] },
      counts: {
        unread: 2,
        tabs: { All: 2, OTP: 1, Personal: 1, Banking: 0, Transactions: 0, Trading: 0, Loyalty: 0, Promotion: 0, Vault: 0 },
        latestOtpTs: now - 5 * 60_000,
      },
      budget,
      budgetPeriod: { resetDay: 1, manualFromMs: null },
      contacts,
      contactsGranted: true,
      previews: true,
      accent: paletteAccent('glass-os', 'light'),
      now,
    });

    assert.equal(snap.v, 2);
    assert.equal(snap.accent, '#0047ff');
    assert.equal(snap.latest[0].body, 'Verification code');
    assert.equal(snap.latest[0].otp, true);
    assert.ok(!JSON.stringify(snap).includes('849201'));
    assert.equal(snap.latest[1].title, 'Aarav Mehta');
    assert.equal(snap.latest[1].unread, true);
    assert.equal(snap.latest[1].unreadCount, 1);
    assert.equal(snap.budget?.daysLeft, 9);
    assert.equal(snap.budget?.categories.length, 3);
});

test('buildWidgetSnapshot excludes Spam, caps lists at 4, omits empty tabs, and never includes Vault', () => {
    const spamThread = makeThread({
      threadId: 3,
      latestMessageId: 303,
      sender: 'JD-SPAMMR',
      displayName: 'Spam Co',
      classification: { category: 'Spam', confidence: 0.99, scores: [0, 0, 0, 0, 0.99], reason: 'ml_linear' },
      preview: 'Win a free prize',
    });
    const personalThreads = Array.from({ length: 6 }, (_, i) =>
      makeThread({ threadId: 10 + i, latestMessageId: 1000 + i, unreadCount: i < 2 ? 1 : 0 })
    );
    const vaultThread = makeThread({ threadId: 99, latestMessageId: 999, preview: 'Secret vault msg' });

    const snap = buildWidgetSnapshot({
      allThreads: [spamThread, ...personalThreads],
      tabThreads: {
        Personal: personalThreads,
        Banking: [],
        Transactions: [makeThread({ threadId: 20, latestMessageId: 200, sender: 'AX-SWIGGY', displayName: 'Swiggy', unreadCount: 0, preview: 'Delivered' })],
        Vault: [vaultThread],
      },
      counts: {
        unread: 2,
        tabs: { All: 7, OTP: 0, Personal: 6, Banking: 0, Transactions: 1, Trading: 0, Loyalty: 0, Promotion: 0, Vault: 1 },
        latestOtpTs: null,
      },
      budget: null,
      contacts,
      contactsGranted: true,
      previews: true,
      accent: paletteAccent('glass-os', 'light'),
      now,
    });

    assert.equal(snap.latest.length, 4);
    assert.ok(snap.latest.every((item) => item.threadId !== 3));
    assert.equal('Vault' in snap.tabs, false);
    assert.equal('Banking' in snap.tabs, false);
    assert.equal(snap.tabs.Personal?.items.length, 4);
    assert.equal(snap.tabs.Personal?.unread, 2);
    assert.ok(snap.tabs.Transactions);
});

test('buildWidgetSnapshot hides OTP tab after 15 minutes', () => {
    const otpThread = makeThread({ threadId: 2, latestMessageId: 202, latestHasOtp: true, preview: 'OTP 123456' });
    const snap = buildWidgetSnapshot({
      allThreads: [otpThread],
      tabThreads: { OTP: [otpThread] },
      counts: {
        unread: 1,
        tabs: { All: 1, OTP: 1, Personal: 0, Banking: 0, Transactions: 0, Trading: 0, Loyalty: 0, Promotion: 0, Vault: 0 },
        latestOtpTs: now - 16 * 60_000,
      },
      budget: null,
      contacts,
      contactsGranted: true,
      previews: true,
      accent: paletteAccent('monochrome', 'dark'),
      now,
    });

    assert.equal(snap.accent, '#f4f4f5');
    assert.equal('OTP' in snap.tabs, false);
    assert.equal(snap.budget, null);
});

test('buildWidgetSnapshot uses real tabUnread counts instead of summing the 6 fetched rows', () => {
    const personalThreads = Array.from({ length: 6 }, (_, i) =>
      makeThread({ threadId: 10 + i, latestMessageId: 1000 + i, unreadCount: 1 })
    );
    const snap = buildWidgetSnapshot({
      allThreads: personalThreads,
      tabThreads: { Personal: personalThreads },
      counts: {
        unread: 14,
        tabs: { All: 14, OTP: 0, Personal: 12, Banking: 0, Transactions: 0, Trading: 0, Loyalty: 0, Promotion: 0, Vault: 0 },
        tabUnread: { All: 14, Personal: 12 },
        latestOtpTs: null,
      },
      budget: null,
      contacts,
      contactsGranted: true,
      previews: true,
      accent: paletteAccent('glass-os', 'light'),
      now,
    });

    assert.equal(snap.tabs.Personal?.items.length, 4);
    assert.equal(snap.tabs.Personal?.unread, 12);
});

test('savedContactsMirror excludes sample c1..c7 contacts and normalizes phone numbers', () => {
    const mirror = savedContactsMirror([
      ...contacts,
      { id: 'c-user-1', name: 'Meera Iyer', phone: '+91 98111 22233', normalizedPhone: '9811122233' },
      { id: 'c-user-2', name: 'Kabir', phone: '09876543210', normalizedPhone: '' },
    ]);
    assert.deepEqual(mirror, {
      '9811122233': 'Meera Iyer',
      '9876543210': 'Kabir',
    });
});
