import { Download } from 'lucide-react';
import { useCallback, useEffect, useRef, useState } from 'react';
import { checkUpdate, installUpdate, type UpdateCheck } from '../api/telephony';
import { useBackLayer } from '../utils/backStack';

export interface AppUpdate {
  /** This app's version, once GitHub has answered. */
  current: string;
  status: string;
  /** What the last Install tap led to (shown in the offer). */
  note: string;
  busy: boolean;
  /** A newer release, checked against GitHub; installing downloads and checks it first. */
  offer: UpdateCheck | null;
  offerOpen: boolean;
  onCheck: () => void;
  onInstall: () => void;
  onLater: () => void;
}

const text = (e: unknown) => (e instanceof Error ? e.message : String(e));
const megabytes = (bytes: number) => (bytes > 0 ? ` (${Math.max(1, Math.round(bytes / 1_000_000))} MB)` : '');

/**
 * Android: Snipt looks for a newer version on GitHub once after each start and offers it;
 * Settings → Updates looks again on request. Nothing is installed until the user taps Install
 * and confirms Android's own question.
 */
export function useAppUpdate(enabled: boolean): AppUpdate {
  const [current, setCurrent] = useState('');
  const [status, setStatus] = useState('');
  const [note, setNote] = useState('');
  const [busy, setBusy] = useState(false);
  const [offer, setOffer] = useState<UpdateCheck | null>(null);
  const [offerOpen, setOfferOpen] = useState(false);
  const running = useRef(false);
  const started = useRef(false);

  const check = useCallback(async (asked: boolean) => {
    if (!enabled || running.current) return;
    running.current = true;
    setBusy(true);
    if (asked) setStatus('Looking for a newer Snipt…');
    try {
      const found = await checkUpdate();
      setCurrent(found.current);
      setOffer(found.version ? found : null);
      setOfferOpen(Boolean(found.version));
      setStatus(found.version ? `Snipt ${found.version} is ready to install.` : `Snipt ${found.current} is the newest version.`);
    } catch (e) {
      if (asked) setStatus(text(e));
    } finally {
      running.current = false;
      setBusy(false);
    }
  }, [enabled]);

  useEffect(() => {
    if (!enabled || started.current) return;
    started.current = true;
    void check(false);
  }, [enabled, check]);

  const install = useCallback(async () => {
    if (running.current) return;
    running.current = true;
    setBusy(true);
    const say = (s: string) => { setStatus(s); setNote(s); };
    say(`Downloading Snipt${offer?.version ? ' ' + offer.version : ''}…`);
    try {
      if (await installUpdate()) {
        setOfferOpen(false);
        say('Android now asks you to confirm the update. Your messages stay.');
      } else {
        say('Allow Snipt to install updates on the screen that opened, then come back and tap Install now again.');
      }
    } catch (e) {
      say(text(e));
    } finally {
      running.current = false;
      setBusy(false);
    }
  }, [offer]);

  return {
    current, status, note, busy, offer, offerOpen,
    onCheck: () => void check(true),
    onInstall: () => void install(),
    onLater: () => setOfferOpen(false),
  };
}

export function UpdateOffer({ update }: { update: AppUpdate }) {
  useBackLayer(true, update.onLater);
  const offer = update.offer;
  if (!offer) return null;
  return (
    <div className="fixed inset-0 z-[70] flex items-center justify-center p-4" role="presentation">
      <button type="button" aria-label="Later" onClick={update.onLater} className="absolute inset-0 bg-black/60" />
      <div
        role="alertdialog"
        aria-modal="true"
        aria-label="Update available"
        className="relative w-full max-w-md rounded-3xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 glass-sheet shadow-2xl p-6 space-y-4"
      >
        <div className="flex items-start gap-3">
          <span className="w-10 h-10 rounded-2xl snipt-accent-bg snipt-accent-on-solid text-white flex items-center justify-center shrink-0">
            <Download className="w-5 h-5" aria-hidden="true" />
          </span>
          <div className="min-w-0">
            <h3 className="font-display text-base font-bold text-slate-900 dark:text-white">
              Snipt {offer.version} is ready{megabytes(offer.size)}
            </h3>
            {offer.notes && (
              <p className="mt-1.5 max-h-[30dvh] overflow-y-auto text-xs leading-relaxed text-slate-600 dark:text-slate-300 whitespace-pre-line">{offer.notes}</p>
            )}
            <p className="mt-2 text-xs text-slate-700 dark:text-slate-200">
              Your messages and settings stay. Android asks once more before it installs.
            </p>
            {update.note && <p className="mt-2 text-xs font-medium text-slate-900 dark:text-white" role="status">{update.note}</p>}
          </div>
        </div>
        <div className="flex flex-col sm:flex-row justify-end gap-2 pt-2">
          <button
            type="button"
            onClick={update.onLater}
            className="px-4 py-2.5 text-xs font-semibold rounded-xl border border-slate-300 dark:border-slate-700"
          >
            Later
          </button>
          <button
            type="button"
            disabled={update.busy}
            onClick={update.onInstall}
            className="px-4 py-2.5 text-xs font-semibold rounded-xl text-white snipt-accent-bg snipt-accent-on-solid disabled:opacity-60"
          >
            Install now
          </button>
        </div>
      </div>
    </div>
  );
}
