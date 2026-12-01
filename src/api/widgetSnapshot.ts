import { getCycleWindow, type BudgetPlannerSummary } from '../engine/budget';
import { normalizePhone, threadTitle, type SavedContact } from '../engine/contacts';
import type { ColorPalette } from '../components/TopBar';
import { otpTabExpires } from './inboxTiming';
import type { InboxTabCounts } from './inboxTabs';
import type { BudgetPeriod, ThreadRow } from './types';

export const WIDGET_TABS = ['Personal', 'OTP', 'Banking', 'Transactions'] as const;
export type WidgetTab = (typeof WIDGET_TABS)[number];

export interface WidgetItem {
  threadId: number;
  msgId: number;
  address: string;
  title: string;
  body: string;
  ts: number;
  unread: boolean;
  unreadCount?: number;
  otp: boolean;
}

export interface WidgetTabData {
  unread: number;
  items: WidgetItem[];
}

export interface WidgetBudget {
  label: string;
  spent: number;
  limit: number;
  daysLeft: number;
  categories: Array<{ name: string; spent: number; limit: number }>;
}

export interface WidgetSnapshot {
  v: 2;
  updatedAt: number;
  previews: boolean;
  unread: number;
  contactsGranted: boolean;
  accent: string;
  newestOtpMs: number;
  latest: WidgetItem[];
  tabs: Partial<Record<WidgetTab, WidgetTabData>>;
  budget: WidgetBudget | null;
}

// Mirrors `--snipt-accent` in src/index.css per [data-palette] and .dark.
const PALETTE_ACCENTS: Record<ColorPalette, { light: string; dark: string }> = {
  'glass-os': { light: '#0047ff', dark: '#0047ff' },
  emerald: { light: '#047857', dark: '#047857' },
  'warm-sand': { light: '#1d4ed8', dark: '#1d4ed8' },
  midnight: { light: '#4f46e5', dark: '#4f46e5' },
  monochrome: { light: '#0d0d0f', dark: '#f4f4f5' },
  rosewood: { light: '#9f1239', dark: '#9f1239' },
  lagoon: { light: '#155e75', dark: '#155e75' },
};

export function paletteAccent(palette: ColorPalette, theme: 'light' | 'dark'): string {
  return (PALETTE_ACCENTS[palette] ?? PALETTE_ACCENTS['glass-os'])[theme];
}

export interface BuildWidgetSnapshotInput {
  allThreads: ThreadRow[];
  tabThreads: Partial<Record<string, ThreadRow[]>>;
  counts: Pick<InboxTabCounts, 'unread' | 'tabs' | 'tabUnread' | 'latestOtpTs' | 'newestOtpMs'>;
  budget: BudgetPlannerSummary | null;
  budgetPeriod?: BudgetPeriod;
  contacts: SavedContact[];
  contactsGranted: boolean;
  previews: boolean;
  accent: string;
  now: number;
}

function toWidgetItem(
  t: ThreadRow,
  contacts: SavedContact[],
  contactsGranted: boolean,
  previews: boolean
): WidgetItem {
  return {
    threadId: t.threadId,
    msgId: t.latestMessageId,
    address: t.sender,
    title: threadTitle(t, contacts, contactsGranted),
    body: t.latestHasOtp ? 'Verification code' : previews ? t.preview : 'New message',
    ts: t.latestTs,
    unread: t.unreadCount > 0,
    unreadCount: Math.max(0, t.unreadCount),
    otp: t.latestHasOtp,
  };
}

function budgetPeriodMeta(budgetPeriod: BudgetPeriod | undefined, now: number): { label: string; daysLeft: number } {
  const resetDay = budgetPeriod?.resetDay ?? 1;
  const win = getCycleWindow(resetDay, now);
  const today = new Date(now);
  const end = new Date(win.endMs);
  const todayStart = new Date(today.getFullYear(), today.getMonth(), today.getDate()).getTime();
  const endStart = new Date(end.getFullYear(), end.getMonth(), end.getDate()).getTime();
  const daysLeft = Math.max(1, Math.round((endStart - todayStart) / 86_400_000) + 1);
  const label =
    resetDay === 1
      ? `${new Intl.DateTimeFormat('en-IN', { month: 'long' }).format(today)} budget`
      : win.label;
  return { label, daysLeft };
}

function buildWidgetTabs(
  tabThreads: Partial<Record<string, ThreadRow[]>>,
  counts: Pick<InboxTabCounts, 'tabs' | 'tabUnread'>,
  contacts: SavedContact[],
  contactsGranted: boolean,
  previews: boolean,
  newestOtpMs: number,
  now: number
): Partial<Record<WidgetTab, WidgetTabData>> {
  const tabs: Partial<Record<WidgetTab, WidgetTabData>> = {};
  for (const tab of WIDGET_TABS) {
    if (tab === 'OTP') {
      const exp = otpTabExpires(newestOtpMs);
      if (exp <= 0 || now > exp) continue;
    }
    const nonSpam = (tabThreads[tab] ?? []).filter((t) => t.classification.category !== 'Spam');
    const tabCount = counts.tabs?.[tab] ?? nonSpam.length;
    if (tabCount <= 0 || nonSpam.length === 0) continue;
    tabs[tab] = {
      unread: counts.tabUnread?.[tab] ?? nonSpam.reduce((sum, t) => sum + Math.max(0, t.unreadCount), 0),
      items: nonSpam.slice(0, 4).map((t) => toWidgetItem(t, contacts, contactsGranted, previews)),
    };
  }
  return tabs;
}

export function savedContactsMirror(contacts: SavedContact[]): Record<string, string> {
  const out: Record<string, string> = {};
  for (const c of contacts) {
    if (/^c[1-7]$/.test(c.id)) continue;
    const norm = normalizePhone(c.normalizedPhone || c.phone);
    const name = c.name.trim();
    if (norm.length >= 10 && name) out[norm] = name;
  }
  return out;
}

function buildWidgetBudget(
  budget: BudgetPlannerSummary | null,
  budgetPeriod: BudgetPeriod | undefined,
  now: number
): WidgetBudget | null {
  if (!budget || budget.totalBudget <= 0) return null;
  const meta = budgetPeriodMeta(budgetPeriod, now);
  return {
    label: meta.label,
    spent: budget.totalSpent,
    limit: budget.totalBudget,
    daysLeft: meta.daysLeft,
    categories: [...budget.categories]
      .sort((x, y) => y.spent - x.spent)
      .slice(0, 3)
      .map((x) => ({ name: x.category, spent: x.spent, limit: x.limit })),
  };
}

export function buildWidgetSnapshot(input: BuildWidgetSnapshotInput): WidgetSnapshot {
  const { allThreads, tabThreads, counts, budget, budgetPeriod, contacts, contactsGranted, previews, accent, now } =
    input;
  const newestOtpMs = counts.newestOtpMs ?? counts.latestOtpTs ?? 0;

  const latest = allThreads
    .filter((t) => t.classification.category !== 'Spam')
    .slice(0, 4)
    .map((t) => toWidgetItem(t, contacts, contactsGranted, previews));

  return {
    v: 2,
    updatedAt: now,
    previews,
    unread: counts.unread,
    contactsGranted,
    accent,
    newestOtpMs,
    latest,
    tabs: buildWidgetTabs(tabThreads, counts, contacts, contactsGranted, previews, newestOtpMs, now),
    budget: buildWidgetBudget(budget, budgetPeriod, now),
  };
}
