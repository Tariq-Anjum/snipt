import { useMemo, useState, type FormEvent, type ReactNode } from 'react';
import type { FinanceSummary, PaymentMethod } from '../api';
import { formatInr } from '../utils/format';

type Account = {
  id?: string;
  bankLabel: string;
  accountLast4: string | null;
  paymentMethod: PaymentMethod;
  balance?: number | null;
  availableCredit?: number | null;
  creditLimit?: number | null;
  statementDay?: number | null;
  dueDay?: number | null;
};

export type AccountSubTab = 'methods' | 'balances' | 'cycles';
const STORAGE_KEY = 'snipt-finance-account-settings-v1';
type Overrides = Record<string, Pick<Account, 'statementDay' | 'dueDay' | 'creditLimit'>>;
const card = 'rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 glass-panel p-4';

function readOverrides(): Overrides {
  try { return JSON.parse(localStorage.getItem(STORAGE_KEY) ?? '{}') ?? {}; }
  catch { return {}; }
}

function accountKey(account: Account) {
  return account.id ?? JSON.stringify([account.bankLabel, account.accountLast4, account.paymentMethod]);
}

function paymentAccounts(summary: FinanceSummary & { paymentMethods?: Account[] }) {
  if (Array.isArray(summary.paymentMethods)) return summary.paymentMethods;
  const accounts = new Map<string, Account>();
  for (const { txn, sender } of summary.transactions) {
    const account = {
      bankLabel: sender,
      accountLast4: txn.accountLast4,
      paymentMethod: txn.paymentMethod,
    };
    accounts.set(accountKey(account), account);
  }
  for (const balance of summary.accountBalances) {
    const account = { ...balance, accountLast4: balance.accountLast4 === 'Main' ? null : balance.accountLast4 };
    // The old summary reports the card's available credit in its balance field.
    accounts.set(accountKey(account), account.paymentMethod === 'Credit Card'
      ? { ...account, balance: undefined, availableCredit: account.balance } : account);
  }
  return [...accounts.values()];
}

function AccountValue({ label, value }: { label: string; value?: string | null }) {
  return <div className="flex justify-between gap-2 text-sm"><dt className="text-slate-700 dark:text-slate-300">{label}</dt><dd className="font-semibold tabular-nums">{value ?? 'Unavailable'}</dd></div>;
}

function AccountSettings({ account, saved, onSave, tab }: {
  account: Account;
  saved: Overrides[string];
  onSave: (settings: Overrides[string]) => void;
  tab: AccountSubTab;
}) {
  const days = tab === 'cycles';
  const [error, setError] = useState('');
  const save = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const fields = new FormData(event.currentTarget);
    const value = (name: string) => {
      const input = fields.get(name);
      return input ? Number(input) : null;
    };
    try {
      onSave(days ? { ...saved, statementDay: value('statement'), dueDay: value('due') } : { ...saved, creditLimit: value('limit') });
      setError('');
    } catch {
      setError('Could not save these settings.');
    }
  };
  return <details className="mt-3">
    <summary className="cursor-pointer text-sm font-semibold snipt-accent-text">{days ? 'Edit cycle in Finance settings' : 'Edit credit limit in Finance settings'}</summary>
    <form onSubmit={save} className="mt-2 flex flex-wrap items-end gap-2">
      {days ? (
        <>
          <NumberField label="Statement day" name="statement" min={1} max={31} value={saved?.statementDay ?? account.statementDay} />
          <NumberField label="Payment due day" name="due" min={1} max={31} value={saved?.dueDay ?? account.dueDay} />
        </>
      ) : <NumberField label="Total credit limit (₹)" name="limit" min={0} step="0.01" value={saved?.creditLimit ?? account.creditLimit} />}
      <button type="submit" className="rounded-lg px-3 py-2 text-xs font-semibold snipt-accent-bg snipt-accent-on-solid">Save</button>
      {error && <p role="alert" className="text-xs text-red-700 dark:text-red-300">{error}</p>}
    </form>
  </details>;
}

function NumberField({ label, name, min, max, value, step = '1' }: {
  label: string; name: string; min: number; max?: number; value?: number | null; step?: string;
}) {
  return <label className="flex flex-col gap-1 text-xs font-medium">{label}
    <input type="number" name={name} min={min} max={max} step={step} defaultValue={value ?? ''}
      className="w-32 rounded-lg border border-slate-300 dark:border-slate-700 bg-transparent p-1.5" />
  </label>;
}

function AccountPanel({ account, saved, tab, onSave }: {
  account: Account;
  saved: Overrides[string];
  tab: AccountSubTab;
  onSave: (values: Overrides[string]) => void;
}) {
  const credit = account.paymentMethod === 'Credit Card';
  const money = (value: number | null | undefined) => value == null ? null : formatInr(value);
  const day = (value: number | null | undefined) => value == null ? null : `Day ${value}`;
  let values: ReactNode = null;
  if (tab === 'balances') values = credit ? (
    <>
      <AccountValue label="Available credit" value={money(account.availableCredit)} />
      <AccountValue label="Total credit limit" value={money(saved?.creditLimit ?? account.creditLimit)} />
    </>
  ) : <AccountValue label="Latest balance" value={money(account.balance)} />;
  if (tab === 'cycles') values = (
    <>
      <AccountValue label="Statement" value={day(saved?.statementDay ?? account.statementDay)} />
      <AccountValue label="Payment due" value={day(saved?.dueDay ?? account.dueDay)} />
    </>
  );
  return <article className={card}>
    <h3 className="font-bold">{account.bankLabel || account.paymentMethod}{account.accountLast4 ? ` · ••${account.accountLast4}` : ''}</h3>
    <p className="text-xs font-medium text-slate-700 dark:text-slate-300">{account.paymentMethod}</p>
    {values && <dl className="mt-3 space-y-2">{values}</dl>}
    {credit && tab !== 'methods' && <AccountSettings account={account} saved={saved} onSave={onSave} tab={tab} />}
  </article>;
}

export function FinanceAccounts({ summary, tab }: { summary: FinanceSummary; tab: AccountSubTab }) {
  const [overrides, setOverrides] = useState(readOverrides);
  const accounts = useMemo(() => paymentAccounts(summary), [summary]);
  const visible = tab === 'cycles' ? accounts.filter((account) => account.paymentMethod === 'Credit Card') : accounts;

  function update(key: string, values: Overrides[string]) {
    const next = { ...overrides, [key]: values };
    localStorage.setItem(STORAGE_KEY, JSON.stringify(next));
    setOverrides(next);
  }

  return <section aria-label={tab === 'cycles' ? 'Card billing cycles' : 'Payment accounts'} className="grid gap-3 md:grid-cols-2">
    {visible.length === 0 && <p className="text-sm font-medium text-slate-700 dark:text-slate-300">
      {tab === 'cycles' ? 'No credit cards found in your messages yet.' : 'No payment accounts found in your messages yet.'}
    </p>}
    {visible.map((account) => {
      const key = accountKey(account);
      return <AccountPanel key={key} account={account} saved={overrides[key]} tab={tab} onSave={(values) => update(key, values)} />;
    })}
  </section>;
}
