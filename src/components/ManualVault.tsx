import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react';
import { LockKeyhole } from 'lucide-react';
import { acquireVaultSecure } from '../api/telephony';
import {
  KEY_INVALIDATED, PIN_REQUIRED, VaultError, lockNativeVault, openVault, removeFromVault, resetVault, saveToVault, unlockVault,
  type VaultConversation,
} from '../api/manualVault';
import type { Capabilities } from '../api/types';

export function ManualVault({ platform, lock, pending, onChanged, onLocked, onSettings, onBack }: {
  platform: Capabilities['platform'];
  lock: 'pin' | 'biometric';
  /** Conversations waiting to be moved in: ids only, so no message text outlives a lock. */
  pending: number[];
  /** The vault membership changed: the inbox lists and counts must be reloaded. */
  onChanged: () => void;
  /** The vault locked; the parent drops anything it was holding for a pending save. */
  onLocked: () => void;
  onSettings: () => void;
  onBack: () => void;
}) {
  const [entries, setEntries] = useState<VaultConversation[] | null>(null);
  const [pin, setPin] = useState('');
  const [error, setError] = useState('');
  const [keyLost, setKeyLost] = useState(false);
  const [resetPin, setResetPin] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [screenProtected, setScreenProtected] = useState(false);
  const generation = useRef(0);
  const lockVault = useCallback(() => {
    generation.current += 1;
    setEntries(null);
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
    const timer = setTimeout(lockVault, 5 * 60_000);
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
      const saved = await openVault(platform);
      if (attempt === generation.current && !document.hidden) setEntries(saved);
    } catch (err) {
      lockVault();
      if (err instanceof VaultError && err.code === KEY_INVALIDATED) setKeyLost(true);
      setError((err as Error).message);
    } finally {
      setPin('');
      setBusy(false);
    }
  }

  async function update(work: () => Promise<VaultConversation[]>, done = () => {}) {
    if (!entries || busy) return;
    const attempt = generation.current;
    setBusy(true);
    setError('');
    try {
      const next = await work();
      if (attempt === generation.current) { setEntries(next); done(); }
      onChanged();
    } catch (err) {
      setError((err as Error).message);
    } finally {
      setBusy(false);
    }
  }

  async function reset() {
    setBusy(true);
    setError('');
    try {
      if (await resetVault(platform, resetPin ?? '')) {
        setKeyLost(false);
        setResetPin(null);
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
        {platform !== 'android' ? (
          <p>Unlocking the manual vault requires the Android app.</p>
        ) : entries ? (
          <>
            {pending.length > 0 && <button type="button" className="snipt-accent-bg snipt-accent-on-solid rounded-lg px-3 py-2 disabled:opacity-50"
              disabled={busy} onClick={() => void update(() => saveToVault(platform, entries, pending, setError), onLocked)}>
              Move {pending.length} {pending.length === 1 ? 'conversation' : 'conversations'} to the vault
            </button>}
            <p className="text-slate-600 dark:text-slate-300">Saved conversations are hidden from the inbox, search, counts and widgets. Remove one from the vault to put it back.</p>
            {entries.length === 0 && <p>No saved conversations.</p>}
            {entries.map((entry) => (
              <details key={entry.id} className="rounded-xl border border-slate-200 dark:border-slate-700 p-3">
                <summary className="cursor-pointer font-semibold">{entry.title}</summary>
                {entry.messages.map((message) => <p key={message.id} className="mt-2 whitespace-pre-wrap break-words">{message.outgoing ? 'You: ' : ''}{message.body}</p>)}
                <button type="button" disabled={busy} onClick={() => void update(() => removeFromVault(platform, entries, entry.id))}
                  className="mt-3 font-semibold text-red-700 dark:text-red-300">Remove from vault</button>
              </details>
            ))}
          </>
        ) : keyLost ? (
          <div className="space-y-2">
            <p>The vault key is no longer valid, usually because the phone's screen lock or fingerprints changed. Your saved conversations are still on this phone, hidden from the inbox.</p>
            {resetPin !== null && <input autoComplete="off" aria-label="Vault PIN" type="password" inputMode="numeric" pattern="[0-9]{6,32}"
              maxLength={32} value={resetPin} onChange={(event) => setResetPin(event.target.value)}
              className="block w-28 rounded-lg border border-slate-300 dark:border-slate-600 px-2 py-2" />}
            <button type="button" disabled={busy || (resetPin !== null && resetPin.length < 6)} onClick={() => void reset()} className="snipt-accent-bg snipt-accent-on-solid rounded-lg px-3 py-2 disabled:opacity-50">
              Reset the vault and return the conversations to the inbox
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
