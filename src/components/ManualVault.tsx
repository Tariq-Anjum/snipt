import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react';
import { LockKeyhole, Trash2 } from 'lucide-react';
import { acquireVaultSecure, openSmsConversation } from '../api/telephony';
import { deleteMessages } from '../api/messages';
import { vaultMigrationPending } from '../api/threads';
import { portfolioData } from '../api/finance';
import { StocksView } from './StocksView';
import type { PortfolioData } from '../engine/portfolioData';
import { MmsAttachments } from './MmsAttachments';
import { formatFullDateTime } from '../utils/format';
import {
  KEY_INVALIDATED, PIN_REQUIRED, VaultError, lockNativeVault, openVault, removeFromVault, resetVault, saveToVault, unlockVault,
  type VaultConversation,
} from '../api/manualVault';
import type { Capabilities } from '../api/types';
import { companionDeleteNotice, isAndroidCompanion } from './InboxActions';

export function ManualVault({ platform, defaultSmsRole, lock, pending, onChanged, onMoving, onLocked, onSettings, onBack, onRequestRole, onNotice }: {
  platform: Capabilities['platform'];
  defaultSmsRole: boolean;
  lock: 'pin' | 'biometric';
  /** Conversations waiting to be moved in: ids only, so no message text outlives a lock. */
  pending: number[];
  /** The vault membership changed: the inbox and portfolio must be refreshed. */
  onChanged: () => void;
  onMoving: (moving: boolean) => void;
  /** The vault locked; the parent drops anything it was holding for a pending save. */
  onLocked: () => void;
  onSettings: () => void;
  onBack: () => void;
  onRequestRole: () => void;
  onNotice?: (message: string) => void;
}) {
  const companionAndroid = isAndroidCompanion(platform, defaultSmsRole);
  const [entries, setEntries] = useState<VaultConversation[] | null>(null);
  const [pin, setPin] = useState('');
  const [error, setError] = useState('');
  const [warnings, setWarnings] = useState<string[]>([]);
  const [showStocks, setShowStocks] = useState(false);
  const expiresAt = useRef(0);
  const [keyLost, setKeyLost] = useState(false);
  const [resetPin, setResetPin] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [migrationPending, setMigrationPending] = useState(false);
  const [screenProtected, setScreenProtected] = useState(false);
  const generation = useRef(0);
  const lockVault = useCallback(() => {
    generation.current += 1;
    setEntries(null);
    setShowStocks(false);
    setPin('');
    onLocked();
    if (platform === 'android') void lockNativeVault(platform).catch(() => {});
  }, [platform, onLocked]);

  useEffect(() => {
    if (platform !== 'android') return;
    let live = true;
    let release: (() => void) | null = null;
    void acquireVaultSecure(platform).then((protectedScreen) => {
      if (!live) { protectedScreen?.(); return; }
      release = protectedScreen;
      setScreenProtected(!!protectedScreen);
      if (!protectedScreen) setError('Screen protection is unavailable.');
    });
    void vaultMigrationPending().then((pending) => {
      if (live) setMigrationPending(pending);
    }).catch((err) => { if (live) setError(String(err)); });
    const onVisibility = () => { if (document.hidden) lockVault(); };
    document.addEventListener('visibilitychange', onVisibility);
    window.addEventListener('pagehide', lockVault);
    return () => {
      live = false;
      generation.current += 1;
      document.removeEventListener('visibilitychange', onVisibility);
      window.removeEventListener('pagehide', lockVault);
      release?.();
      void lockNativeVault(platform).catch(() => {});
    };
  }, [lockVault, platform]);

  useEffect(() => {
    if (!entries) return;
    const timer = setTimeout(lockVault, Math.max(0, expiresAt.current - performance.now()));
    return () => clearTimeout(timer);
  }, [entries !== null, lockVault]);

  async function unlock(event: FormEvent) {
    event.preventDefault();
    if (!screenProtected) return;
    setError('');
    setBusy(true);
    const attempt = generation.current;
    try {
      await unlockVault(platform, lock, pin);
      if (document.hidden || attempt !== generation.current) {
        await lockNativeVault(platform);
        return;
      }
      expiresAt.current = performance.now() + 5 * 60_000;
      const saved = await openVault();
      if (attempt === generation.current && !document.hidden) {
        setMigrationPending(false);
        setEntries(saved);
      }
    } catch (err) {
      lockVault();
      if (err instanceof VaultError && err.code === KEY_INVALIDATED) setKeyLost(true);
      setError((err as Error).message);
    } finally {
      setPin('');
      setBusy(false);
    }
  }

  async function update(work: () => Promise<string[]>, done = () => {}) {
    if (!entries || busy) return;
    const attempt = generation.current;
    setBusy(true);
    setError('');
    setWarnings([]);
    onMoving(true);
    try {
      const cleanupWarnings = await work();
      setWarnings(cleanupWarnings);
      if (attempt === generation.current) {
        done();
        const next = await openVault();
        if (attempt === generation.current) setEntries(next);
      }
    } catch (err) {
      setError((err as Error).message);
    } finally {
      onMoving(false);
      setBusy(false);
    }
  }

  async function deleteVaultMessage(messageId: number): Promise<string[]> {
    const result = await deleteMessages([messageId]);
    if (result.deleted > 0) {
      onChanged();
      if (result.failedIds.length === 0 && companionAndroid) {
        onNotice?.(companionDeleteNotice('Message deleted from Snipt.', platform, defaultSmsRole));
      }
    }
    return result.failedIds.length > 0
      ? ['Could not delete the message from the system SMS store; it is kept. Try again.']
      : [];
  }

  async function reset() {
    setBusy(true);
    setError('');
    try {
      if (await resetVault(platform, resetPin ?? '')) {
        setKeyLost(false);
        setResetPin(null);
        setMigrationPending(false);
        onChanged();
      }
    } catch (err) {
      // No screen lock on this phone: the vault PIN stands in for it.
      if (resetPin !== null || (err instanceof VaultError && err.code === PIN_REQUIRED)) setResetPin('');
      setError((err as Error).message);
    } finally {
      setBusy(false);
    }
  }

  return (
    <section aria-label="Manual vault" className="flex-1 overflow-auto p-4 text-sm">
      <div className="glass-panel mx-auto max-w-2xl rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 space-y-3">
        <button type="button" onClick={onBack} className="text-sm font-semibold snipt-accent-text">← Back to inbox</button>
        <div className="flex items-center justify-between gap-2">
          <h2 className="flex items-center gap-2 text-lg font-bold"><LockKeyhole size={18} />Vault</h2>
          {entries && <button type="button" onClick={lockVault} className="text-xs font-semibold">Lock</button>}
        </div>
        {companionAndroid && (
          <div role="note" className="rounded-xl border border-amber-200 dark:border-amber-800/70 bg-amber-50 dark:bg-amber-950/40 p-3 space-y-2 text-amber-950 dark:text-amber-100">
            <p>The Vault hides conversations inside Snipt only. Your phone still keeps its own copy of these messages, which your main texting app (and Google Messages chat/RCS) can show. Deleting here removes only Snipt&apos;s copy while Snipt isn&apos;t your default SMS app. Make Snipt your default SMS app to also delete the phone&apos;s SMS/MMS copy when you delete a message.</p>
            <button type="button" onClick={onRequestRole} className="snipt-accent-bg snipt-accent-on-solid rounded-lg px-3 py-1.5 text-xs font-semibold">
              Make Snipt default
            </button>
          </div>
        )}
        {warnings.map((warning) => <p key={warning} role="alert" className="text-red-700 dark:text-red-300">{warning}</p>)}
        {migrationPending && <p role="status">Unlock the vault once to encrypt conversations saved before this update.</p>}
        {platform !== 'android' ? (
          <p>Unlocking the manual vault requires the Android app.</p>
        ) : entries ? (
          <>
            <button type="button" className="block text-sm font-semibold snipt-accent-text"
              onClick={() => setShowStocks(!showStocks)}>
              {showStocks ? 'Show conversations' : 'Show stocks and holdings'}
            </button>
            {showStocks ? <VaultStocks /> : <>
              {pending.length > 0 && <button type="button" className="snipt-accent-bg snipt-accent-on-solid rounded-lg px-3 py-2 disabled:opacity-50"
                disabled={busy} onClick={() => void update(() => saveToVault(pending), onLocked)}>
                Move {pending.length} {pending.length === 1 ? 'conversation' : 'conversations'} to the vault
              </button>}
              <p className="text-slate-600 dark:text-slate-300">Snipt encrypts saved messages. Google Messages and the Android SMS store can still have copies. Open the conversation in your default SMS app to delete its copies.</p>
              {entries.length === 0 && <p>No saved conversations.</p>}
              {entries.map((entry) => (
                <VaultConversationCard
                  key={entry.id}
                  entry={entry}
                  busy={busy}
                  onOpenSms={() => void openSmsConversation(platform, entry.address).catch((err) => setError(String(err)))}
                  onDeleteMessage={(id) => void update(() => deleteVaultMessage(id))}
                  onRemove={() => void update(() => removeFromVault(entry.id))}
                />
              ))}
            </>}
          </>
        ) : keyLost ? (
          <div className="space-y-2">
            <p>The vault key is no longer valid. Resetting the vault permanently erases its key and saved conversations. Backups protected by this vault key will become unreadable.</p>
            {resetPin !== null && <input autoComplete="off" aria-label="Vault PIN" type="password" inputMode="numeric" pattern="[0-9]{6,32}"
              maxLength={32} value={resetPin} onChange={(event) => setResetPin(event.target.value)}
              className="block w-28 rounded-lg border border-slate-300 dark:border-slate-600 px-2 py-2" />}
            <button type="button" disabled={busy || (resetPin !== null && resetPin.length < 6)} onClick={() => void reset()} className="snipt-accent-bg snipt-accent-on-solid rounded-lg px-3 py-2 disabled:opacity-50">
              Reset and erase the vault
            </button>
          </div>
        ) : screenProtected ? (
          <form onSubmit={unlock} className="flex flex-wrap gap-2 items-center">
            {lock === 'pin' && <input autoComplete="off" aria-label="Vault PIN" type="password" inputMode="numeric" pattern="[0-9]{6,32}"
              required maxLength={32} value={pin} onChange={(event) => setPin(event.target.value)} className="w-28 rounded-lg border border-slate-300 dark:border-slate-600 px-2 py-2" />}
            <button type="submit" disabled={busy} className="snipt-accent-bg snipt-accent-on-solid rounded-lg px-3 py-2 disabled:opacity-50">
              {lock === 'pin' ? 'Unlock with PIN' : 'Unlock with device screen lock'}
            </button>
            <button type="button" onClick={onSettings} className="px-2 py-2">Vault settings</button>
          </form>
        ) : null}
        {error && <p role="alert" className="text-red-700 dark:text-red-300">{error}</p>}
      </div>
    </section>
  );
}

function VaultStocks() {
  const [data, setData] = useState<PortfolioData | null>(null);
  const [error, setError] = useState(false);
  useEffect(() => {
    let live = true;
    portfolioData(true).then((result) => {
      if (live) setData(result);
    }).catch(() => {
      if (live) setError(true);
    });
    return () => { live = false; };
  }, []);
  if (error) return <p role="alert">Could not load stocks and holdings.</p>;
  if (!data) return <p role="status">Loading stocks and holdings…</p>;
  const ltpMap = Object.fromEntries(Object.entries(data.stockLtp).map(([symbol, quote]) => [symbol, quote.price]));
  return <StocksView trades={data.stockTrades.filter((trade) => !trade.hidden)} ltpMap={ltpMap} />;
}

export function VaultConversationCard({ entry, busy, onOpenSms, onDeleteMessage, onRemove }: {
  entry: VaultConversation;
  busy: boolean;
  onOpenSms: () => void;
  onDeleteMessage: (messageId: number) => void;
  onRemove: () => void;
}) {
  return (
    <details className="rounded-xl border border-slate-200 dark:border-slate-700 p-3">
      <summary className="cursor-pointer font-semibold">{entry.title}</summary>
      {entry.unavailable && <p className="mt-2">These messages need the vault key from the original Snipt installation.</p>}
      {entry.messages.map((message) => (
        <div key={message.id} className="mt-2">
          <p className="whitespace-pre-wrap break-words">{message.outgoing ? 'You: ' : ''}{message.body}</p>
          {message.attachments.length > 0 && <MmsAttachments attachments={message.attachments} />}
          <div className="mt-1 flex items-center gap-2 text-[11px] text-slate-500 dark:text-slate-400">
            {message.timestampMs !== undefined && (
              <span className="font-mono tabular-nums">{formatFullDateTime(message.timestampMs)}</span>
            )}
            <button
              type="button"
              disabled={busy}
              onClick={() => onDeleteMessage(message.id)}
              aria-label={`Delete message ${message.id}`}
              className="p-1 rounded text-slate-400 hover:text-red-600 disabled:opacity-50 transition-colors"
            >
              <Trash2 className="w-3.5 h-3.5" aria-hidden="true" />
            </button>
          </div>
        </div>
      ))}
      <div className="mt-3 flex flex-wrap gap-3">
        <button type="button" className="font-semibold" onClick={onOpenSms}>
          {entry.address && !entry.address.startsWith('companion:') ? 'Open in default SMS app' : 'Open default SMS app'}
        </button>
        {!entry.unavailable && <button type="button" disabled={busy} onClick={onRemove}
          className="font-semibold text-red-700 dark:text-red-300">Remove from vault</button>}
      </div>
    </details>
  );
}
