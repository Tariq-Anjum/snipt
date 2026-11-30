import { useCallback, useEffect, useState, type FormEvent, type ReactNode } from 'react';
import { paymentMethods, setPaymentMethodOverride } from '../api';
import type { AccountKind, PaymentMethodDetails, PaymentMethodOverride } from '../engine/paymentMethods';
import { formatInr } from '../utils/format';

export type AccountSubTab = 'methods' | 'balances' | 'cycles';
const card = 'rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 glass-panel p-4';
const KIND_LABEL: Record<AccountKind, string> = {
  account: 'Bank account', creditCard: 'Credit card', debitCard: 'Debit card', wallet: 'Wallet',
};

function AccountValue({ label, value }: { label: string; value?: string | null }) {
  return <div className="flex justify-between gap-2 text-sm"><dt className="text-slate-700 dark:text-slate-300">{label}</dt><dd className="font-semibold tabular-nums">{value ?? 'Unavailable'}</dd></div>;
}

function NumberField({ label, name, min, max, value, step = '1' }: {
  label: string; name: string; min: number; max?: number; value?: number | null; step?: string;
}) {
  return <label className="flex flex-col gap-1 text-xs font-medium">{label}
    <input type="number" name={name} min={min} max={max} step={step} defaultValue={value ?? ''}
      className="w-32 rounded-lg border border-slate-300 dark:border-slate-700 bg-transparent p-1.5" />
  </label>;
}

/** A blank field clears the manual value and goes back to what the messages say. */
const fieldValue = (fields: FormData, name: string) => {
  const input = fields.get(name);
  return input === null || input === '' ? null : Number(input);
};

function AccountSettings({ method, tab, onSave }: {
  method: PaymentMethodDetails;
  tab: AccountSubTab;
  onSave: (values: PaymentMethodOverride) => Promise<void>;
}) {
  const days = tab === 'cycles';
  const [error, setError] = useState('');
  const save = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const fields = new FormData(event.currentTarget);
    try {
      await onSave(days
        ? { statementDay: fieldValue(fields, 'statement'), dueDay: fieldValue(fields, 'due') }
        : { totalCreditLimit: fieldValue(fields, 'limit'), availableCreditLimit: fieldValue(fields, 'available') });
      setError('');
    } catch {
      setError('Could not save these settings.');
    }
  };
  return <details className="mt-3">
    <summary className="cursor-pointer text-sm font-semibold snipt-accent-text">{days ? 'Edit cycle in Finance settings' : 'Edit credit limit in Finance settings'}</summary>
    <form onSubmit={(event) => void save(event)} className="mt-2 flex flex-wrap items-end gap-2">
      {days ? (
        <>
          <NumberField label="Statement day" name="statement" min={1} max={31} value={method.statementDay} />
          <NumberField label="Payment due day" name="due" min={1} max={31} value={method.dueDay} />
        </>
      ) : (
        <>
          <NumberField label="Total credit limit (₹)" name="limit" min={0} step="0.01" value={method.totalCreditLimit} />
          <NumberField label="Available credit (₹)" name="available" min={0} step="0.01" value={method.availableCreditLimit} />
        </>
      )}
      <button type="submit" className="rounded-lg px-3 py-2 text-xs font-semibold snipt-accent-bg snipt-accent-on-solid">Save</button>
      {error && <p role="alert" className="text-xs text-red-700 dark:text-red-300">{error}</p>}
    </form>
  </details>;
}

function AccountPanel({ method, tab, onSave }: {
  method: PaymentMethodDetails;
  tab: AccountSubTab;
  onSave: (values: PaymentMethodOverride) => Promise<void>;
}) {
  const credit = method.kind === 'creditCard';
  const money = (value: number | null) => value === null ? null : formatInr(value);
  const day = (value: number | null) => value === null ? null : `Day ${value}`;
  let values: ReactNode = null;
  if (tab === 'balances') values = credit ? (
    <>
      <AccountValue label="Available credit" value={money(method.availableCreditLimit)} />
      <AccountValue label="Total credit limit" value={money(method.totalCreditLimit)} />
    </>
  ) : (
    <>
      <AccountValue label="Latest balance" value={money(method.latestBalance)} />
      {method.balanceUpdatedAtMs !== null && <AccountValue label="As of" value={new Date(method.balanceUpdatedAtMs).toLocaleDateString('en-IN')} />}
    </>
  );
  if (tab === 'cycles') values = (
    <>
      <AccountValue label="Statement" value={day(method.statementDay)} />
      <AccountValue label="Payment due" value={day(method.dueDay)} />
    </>
  );
  return <article className={card}>
    <h3 className="font-bold">{method.bank || KIND_LABEL[method.kind]}{method.lastDigits ? ` · ••${method.lastDigits}` : ''}</h3>
    <p className="text-xs font-medium text-slate-700 dark:text-slate-300">{KIND_LABEL[method.kind]}</p>
    {values && <dl className="mt-3 space-y-2">{values}</dl>}
    {credit && tab !== 'methods' && <AccountSettings method={method} tab={tab} onSave={onSave} />}
  </article>;
}

/** Payment methods, billing cycles and balances from the core's payment-method model. */
export function FinanceAccounts({ version, tab }: { version: number; tab: AccountSubTab }) {
  const [methods, setMethods] = useState<PaymentMethodDetails[] | null>(null);
  const [error, setError] = useState('');
  const load = useCallback(() => paymentMethods().then((rows) => { setMethods(rows); setError(''); })
    .catch(() => setError('Could not load your payment methods.')), []);
  useEffect(() => { void load(); }, [load, version]);

  if (error) return <p role="alert" className="text-sm font-medium text-red-700 dark:text-red-300">{error}</p>;
  if (!methods) return <p className="text-sm font-medium text-slate-700 dark:text-slate-300">Loading payment methods...</p>;
  const visible = tab === 'cycles' ? methods.filter((method) => method.kind === 'creditCard') : methods;

  async function update(id: string, values: PaymentMethodOverride) {
    await setPaymentMethodOverride(id, values);
    await load();
  }

  return <section aria-label={tab === 'cycles' ? 'Card billing cycles' : 'Payment accounts'} className="grid gap-3 md:grid-cols-2">
    {visible.length === 0 && <p className="text-sm font-medium text-slate-700 dark:text-slate-300">
      {tab === 'cycles' ? 'No credit cards found in your messages yet.' : 'No payment accounts found in your messages yet.'}
    </p>}
    {visible.map((method) => <AccountPanel key={method.id} method={method} tab={tab} onSave={(values) => update(method.id, values)} />)}
  </section>;
}
