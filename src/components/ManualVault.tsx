import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react';
import { LockKeyhole } from 'lucide-react';
import { acquireVaultSecure } from '../api/telephony';
import { copyConversation, lockNativeVault, readVault, unlockVault, writeVault, type VaultConversation } from '../api/manualVault';
import type { Capabilities, ThreadRow } from '../api/types';

export function ManualVault({ platform, lock, pending, onSaved, onSettings, onBack }: {
  platform: Capabilities['platform'];
  lock: 'pin' | 'biometric';
  pending: ThreadRow[];
  onSaved: () => void;
  onSettings: () => void;
  onBack: () => void;
}) {
  const [entries, setEntries] = useState<VaultConversation[] | null>(null);
  const [pin, setPin] = useState('');
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const [screenProtected, setScreenProtected] = useState(false);
  const generation = useRef(0);
  const lockVault = useCallback(() => {
    generation.current += 1;
    setEntries(null);
    setPin('');
    if (platform === 'android') void lockNativeVault(platform).catch(() => {});
  }, [platform]);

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
      const saved = await readVault(platform);
      if (attempt === generation.current && !document.hidden) setEntries(saved);
    } catch (err) {
      lockVault();
      setError((err as Error).message);
    } finally {
      setPin('');
      setBusy(false);
    }
  }

  async function updateVault(remove?: number) {
    if (!entries || busy) return;
    const attempt = generation.current;
    setBusy(true);
    setError('');
    try {
      const added = remove === undefined ? await Promise.all(pending.map(copyConversation)) : [];
      if (attempt !== generation.current) return;
      const next = [...entries.filter((entry) =>
        entry.id !== remove && !added.some((replacement) => replacement.id === entry.id)), ...added];
      await writeVault(platform, next);
      if (attempt === generation.current) setEntries(next);
      onSaved();
    } catch (err) {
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
              disabled={busy} onClick={() => void updateVault()}>Save encrypted copies ({pending.length})</button>}
            <p className="text-slate-600 dark:text-slate-300">The vault stores conversation text. Original messages stay in the inbox.</p>
            {entries.length === 0 && <p>No saved conversations.</p>}
            {entries.map((entry) => (
              <details key={entry.id} className="rounded-xl border border-slate-200 dark:border-slate-700 p-3">
                <summary className="cursor-pointer font-semibold">{entry.title}</summary>
                {entry.messages.map((message) => <p key={message.id} className="mt-2 whitespace-pre-wrap break-words">{message.outgoing ? 'You: ' : ''}{message.body}</p>)}
                <button type="button" disabled={busy} onClick={() => void updateVault(entry.id)} className="mt-3 font-semibold text-red-700 dark:text-red-300">Remove from vault</button>
              </details>
            ))}
          </>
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
