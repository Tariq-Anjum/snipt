import {
  CheckCircle2,
  Cloud,
  Download,
  Eye,
  EyeOff,
  HardDrive,
  Lock,
  Upload,
} from 'lucide-react';
import { useEffect, useReducer, useRef, useState, type ChangeEvent } from 'react';
import {
  AmbiguousTradeSourceError,
  backupCreate,
  backupRestore,
  backupRestorePicked,
  backupRestoreResume,
  backupSave,
  CLOUD_BACKUP_PROVIDERS,
  downloadText,
  type CloudBackupProvider,
  type RestoreReport,
} from '../api';
import {
  abortRestoreAttempt,
  lockNativeVault,
  restoreUnlockMode,
  unlockAndResumeRestore,
} from '../api/manualVault';
import { formatFullDateTime } from '../utils/format';

export interface CloudBackupSectionProps {
  preferredProvider: CloudBackupProvider;
  onChangeProvider: (provider: CloudBackupProvider) => void;
  lastBackupAtMs: number | null;
  onBackupSuccess: (timestampMs: number) => void;
  onRestored: (report: RestoreReport) => void;
  /** Linux viewer: restore only (backups are made on the phone). */
  readOnly: boolean;
  /**
   * Native save/open picker (SAF / file dialog) exists; else download + file
   * input. `null` while the platform is still unknown: the controls wait, so
   * a backup can never take the browser path (whose commands the native
   * webview is not granted) before capabilities load.
   */
  nativePicker: boolean | null;
  /** Android: explicit re-import of phone inbox rows Snipt never stored. */
  onImportMissing?: () => Promise<number>;
  /** Optional navigation to the normal Vault screen (never unlocks or reveals here). */
  onOpenVault?: () => void;
}

const MAX_BACKUP_FILE_BYTES = 64 * 1024 * 1024;
const NEEDS_UNLOCK_MESSAGE =
  'Some messages in this backup are already in your Vault. Unlock the Vault to finish restoring. Nothing has been restored yet.';

export function formatAmbiguousTradeMessage(
  count: number,
  day: string,
  ordinary = 0,
  vaulted = 0,
): string {
  const copies = count > 0 ? count : 'multiple';
  const when = day ? ` from ${day}` : '';
  if (vaulted === 0) {
    return `This backup matches ${copies} copies of a message${when}. Open that conversation, delete the copy you don't want, then restore again.`;
  }
  if (ordinary === 0) {
    return `This backup matches ${copies} copies of a vaulted message${when}. Open the Vault, delete the copy you don't want, then restore again.`;
  }
  return `This backup matches ${copies} copies of a message${when}: ${ordinary} in your chats and ${vaulted} in the Vault. Delete the copy you don't want there, then restore again.`;
}

export interface RestoreUiState {
  busy: boolean;
  statusMessage: string | null;
  errorMessage: string | null;
  showOpenVault: boolean;
  vaultRestore: { name: string; mode: 'pin' | 'biometric' } | null;
}

export const INITIAL_RESTORE_UI_STATE: RestoreUiState = {
  busy: false,
  statusMessage: null,
  errorMessage: null,
  showOpenVault: false,
  vaultRestore: null,
};

export type RestoreUiAction =
  | { type: 'START_OP'; clearPanel?: boolean }
  | { type: 'SET_BUSY'; busy: boolean }
  | { type: 'SET_STATUS'; message: string | null }
  | { type: 'SET_ERROR'; message: string | null; showOpenVault?: boolean; clearPanel?: boolean }
  | { type: 'NEEDS_UNLOCK'; name: string; mode: 'pin' | 'biometric' }
  | { type: 'RESTORE_SUCCEEDED'; message: string }
  | { type: 'CANCEL_RESTORE' }
  | { type: 'UNLOCK_PANEL_ERROR'; message: string; clearPanel: boolean };

export function restoreUiReducer(state: RestoreUiState, action: RestoreUiAction): RestoreUiState {
  switch (action.type) {
    case 'START_OP':
      return {
        ...state,
        busy: true,
        statusMessage: null,
        errorMessage: null,
        showOpenVault: false,
        vaultRestore: action.clearPanel ? null : state.vaultRestore,
      };
    case 'SET_BUSY':
      return { ...state, busy: action.busy };
    case 'SET_STATUS':
      return { ...state, statusMessage: action.message, errorMessage: null, showOpenVault: false };
    case 'SET_ERROR':
      return {
        ...state,
        errorMessage: action.message,
        showOpenVault: Boolean(action.showOpenVault),
        statusMessage: null,
        vaultRestore: action.clearPanel ? null : state.vaultRestore,
      };
    case 'NEEDS_UNLOCK':
      return {
        ...state,
        vaultRestore: { name: action.name, mode: action.mode },
        statusMessage: NEEDS_UNLOCK_MESSAGE,
        errorMessage: null,
        showOpenVault: false,
      };
    case 'RESTORE_SUCCEEDED':
      return {
        ...state,
        vaultRestore: null,
        statusMessage: action.message,
        errorMessage: null,
        showOpenVault: false,
      };
    case 'CANCEL_RESTORE':
      return {
        ...state,
        vaultRestore: null,
        errorMessage: null,
        showOpenVault: false,
        statusMessage: 'Restore cancelled: nothing was restored.',
      };
    case 'UNLOCK_PANEL_ERROR':
      return {
        ...state,
        errorMessage: action.message,
        showOpenVault: false,
        statusMessage: null,
        vaultRestore: action.clearPanel ? null : state.vaultRestore,
      };
  }
}

export const vaultBackupNote = (excluded = 0) =>
  excluded > 0
    ? ` ${excluded.toLocaleString('en-IN')} messages saved before this update were left out. Unlock the Vault to encrypt them, then back up again.`
    : '';

export function CloudBackupSection({
  preferredProvider,
  onChangeProvider,
  lastBackupAtMs,
  onBackupSuccess,
  onRestored,
  readOnly,
  nativePicker,
  onImportMissing,
  onOpenVault,
}: CloudBackupSectionProps) {
  const [passphrase, setPassphrase] = useState('');
  const [showPassphrase, setShowPassphrase] = useState(false);
  const [vaultPin, setVaultPin] = useState('');
  const [ui, dispatch] = useReducer(restoreUiReducer, INITIAL_RESTORE_UI_STATE);
  const pendingRef = useRef(false);
  const restoreUnlockingRef = useRef(false);
  const restoreAttemptIdRef = useRef<number | undefined>(undefined);
  const restoreCancelledRef = useRef(false);
  pendingRef.current = ui.vaultRestore !== null;
  const fileInputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    const clearRestoreSession = () => {
      restoreCancelledRef.current = true;
      const attemptId = restoreAttemptIdRef.current;
      restoreAttemptIdRef.current = undefined;
      if (restoreUnlockingRef.current || attemptId !== undefined) {
        void abortRestoreAttempt('android', attemptId).catch(() => {});
      }
      if (pendingRef.current || restoreUnlockingRef.current) void backupRestoreResume(false).catch(() => {});
    };
    const onVisibility = () => {
      if (document.hidden && restoreUnlockingRef.current) {
        void lockNativeVault('android').catch(() => {});
      }
    };
    document.addEventListener('visibilitychange', onVisibility);
    window.addEventListener('pagehide', clearRestoreSession);
    return () => {
      document.removeEventListener('visibilitychange', onVisibility);
      window.removeEventListener('pagehide', clearRestoreSession);
      clearRestoreSession();
    };
  }, []);

  const selectedProviderMeta =
    CLOUD_BACKUP_PROVIDERS.find((p) => p.id === preferredProvider) ??
    CLOUD_BACKUP_PROVIDERS[0];

  const handleCreateBackup = async () => {
    dispatch({ type: 'SET_ERROR', message: null });
    dispatch({ type: 'SET_STATUS', message: null });

    if (passphrase.trim().length < 6) {
      dispatch({
        type: 'SET_ERROR',
        message: 'Enter a backup passphrase of at least 6 characters to lock your archive.',
      });
      return;
    }

    if (nativePicker === null) return;
    dispatch({ type: 'SET_BUSY', busy: true });
    try {
      if (nativePicker) {
        // The system picker lists the installed cloud apps (Drive, OneDrive,
        // Dropbox, ...) and local folders; the provider card is a hint only.
        const saved = await backupSave(passphrase);
        if (saved.cancelled) {
          dispatch({ type: 'SET_STATUS', message: 'Backup cancelled: nothing was saved.' });
        } else {
          onBackupSuccess(Date.now());
          dispatch({
            type: 'SET_STATUS',
            message: `Encrypted ${saved.messageCount.toLocaleString('en-IN')} messages with AES-256-GCM and saved ${saved.filename}.${vaultBackupNote(saved.vaultExcluded)}`,
          });
        }
      } else {
        const file = await backupCreate(passphrase);
        downloadText(file.filename, file.content);
        onBackupSuccess(Date.now());
        dispatch({
          type: 'SET_STATUS',
          message: `Encrypted ${file.messageCount.toLocaleString('en-IN')} messages with AES-256-GCM into ${file.filename} (ready for ${selectedProviderMeta.label}).${vaultBackupNote(file.vaultExcluded)}`,
        });
      }
    } catch (err) {
      dispatch({
        type: 'SET_ERROR',
        message: err instanceof Error ? err.message : 'Failed to create encrypted backup.',
      });
    } finally {
      // The passphrase is only needed for this call.
      setPassphrase('');
      setShowPassphrase(false);
      dispatch({ type: 'SET_BUSY', busy: false });
    }
  };

  const handleRestoreClick = () => {
    dispatch({ type: 'SET_ERROR', message: null });
    dispatch({ type: 'SET_STATUS', message: null });
    if (nativePicker === null) return;
    if (!passphrase.trim()) {
      dispatch({
        type: 'SET_ERROR',
        message: 'Enter the passphrase that locked your .mysms.enc file before choosing it.',
      });
      return;
    }
    if (nativePicker) {
      void handleRestoreNative();
      return;
    }
    fileInputRef.current?.click();
  };

  const handleImportMissing = async () => {
    if (!onImportMissing) return;
    dispatch({ type: 'START_OP' });
    try {
      const n = await onImportMissing();
      dispatch({
        type: 'SET_STATUS',
        message:
          n > 0
            ? `Imported ${n.toLocaleString('en-IN')} phone messages Snipt had not stored.`
            : 'Nothing to import: every phone inbox message is already in Snipt (or was deleted here).',
      });
    } catch (err) {
      dispatch({
        type: 'SET_ERROR',
        message: err instanceof Error ? err.message : 'Could not read the phone inbox.',
      });
    } finally {
      dispatch({ type: 'SET_BUSY', busy: false });
    }
  };

  const restoredMessage = (report: RestoreReport, name: string) =>
    `Restored ${report.ingest.inserted.toLocaleString('en-IN')} messages (${report.ingest.skippedExisting.toLocaleString('en-IN')} already present), ${report.archivedThreads} archived threads and ${report.blockedSenders} blocked senders${name ? ` from ${name}` : ''}.`;

  const wrongPassphraseHint = (err: unknown) => {
    const m = err instanceof Error ? err.message : '';
    return /passphrase/i.test(m)
      ? `${m} Re-enter the passphrase and choose the file again.`
      : m || 'Could not decrypt this backup file.';
  };

  const dispatchRestoreError = (err: unknown, fromUnlockPanel = false) => {
    if (err instanceof AmbiguousTradeSourceError) {
      dispatch({
        type: 'SET_ERROR',
        message: formatAmbiguousTradeMessage(err.count, err.day, err.ordinary, err.vaulted),
        showOpenVault: err.vaulted > 0,
        clearPanel: true,
      });
      return;
    }
    if (fromUnlockPanel) {
      const message = err instanceof Error ? err.message : 'Could not unlock the Vault.';
      dispatch({
        type: 'UNLOCK_PANEL_ERROR',
        message,
        clearPanel: message.includes('Choose the backup again'),
      });
      return;
    }
    dispatch({ type: 'SET_ERROR', message: wrongPassphraseHint(err), clearPanel: true });
  };

  const handleRestoreNative = async () => {
    dispatch({ type: 'START_OP', clearPanel: true });
    try {
      const r = await backupRestorePicked(passphrase);
      if (r.needsUnlock) {
        dispatch({ type: 'NEEDS_UNLOCK', name: r.name, mode: await restoreUnlockMode() });
      } else if (r.cancelled || !r.report) {
        dispatch({ type: 'SET_STATUS', message: 'Restore cancelled: no file was chosen.' });
      } else {
        onRestored(r.report);
        dispatch({ type: 'RESTORE_SUCCEEDED', message: restoredMessage(r.report, r.name) });
      }
    } catch (err) {
      dispatchRestoreError(err);
    } finally {
      setPassphrase('');
      setShowPassphrase(false);
      dispatch({ type: 'SET_BUSY', busy: false });
    }
  };

  const handleVaultRestoreConfirm = async () => {
    if (!ui.vaultRestore) return;
    const restoreName = ui.vaultRestore.name;
    dispatch({ type: 'START_OP' });
    restoreCancelledRef.current = false;
    restoreAttemptIdRef.current = undefined;
    restoreUnlockingRef.current = true;
    try {
      const report = await unlockAndResumeRestore(vaultPin, {
        onAttempt: (id) => {
          restoreAttemptIdRef.current = id;
        },
        isCancelled: () => restoreCancelledRef.current,
      });
      if (restoreCancelledRef.current) return;
      if (report) {
        onRestored(report);
        dispatch({ type: 'RESTORE_SUCCEEDED', message: restoredMessage(report, restoreName) });
      } else {
        dispatch({
          type: 'SET_ERROR',
          message: 'The Vault locked again before the restore finished. Try again.',
        });
      }
    } catch (err) {
      if (!restoreCancelledRef.current) dispatchRestoreError(err, true);
    } finally {
      restoreUnlockingRef.current = false;
      restoreAttemptIdRef.current = undefined;
      setVaultPin('');
      dispatch({ type: 'SET_BUSY', busy: false });
    }
  };

  const handleVaultRestoreCancel = () => {
    restoreCancelledRef.current = true;
    const attemptId = restoreAttemptIdRef.current;
    restoreAttemptIdRef.current = undefined;
    void backupRestoreResume(false).catch(() => {});
    if (restoreUnlockingRef.current || attemptId !== undefined) {
      void abortRestoreAttempt('android', attemptId).catch(() => {});
    }
    setVaultPin('');
    dispatch({ type: 'CANCEL_RESTORE' });
  };

  const handleFileSelected = async (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = '';
    if (!file) return;

    dispatch({ type: 'START_OP', clearPanel: true });

    try {
      // Refuse oversized files before reading them into memory (the core's
      // own cap applies after IPC; the Android picker uses the same limit).
      if (file.size > MAX_BACKUP_FILE_BYTES) {
        throw new Error('Backup file is too large (over 64 MiB).');
      }
      const text = await file.text();
      const report = await backupRestore(text, passphrase);
      onRestored(report);
      dispatch({ type: 'RESTORE_SUCCEEDED', message: restoredMessage(report, file.name) });
    } catch (err) {
      dispatchRestoreError(err);
    } finally {
      setPassphrase('');
      setShowPassphrase(false);
      dispatch({ type: 'SET_BUSY', busy: false });
    }
  };

  return (
    <section
      aria-label="Encrypted cloud and device backup"
      className="bg-white dark:bg-slate-900 glass-panel border border-slate-200 dark:border-slate-800 rounded-2xl overflow-hidden"
    >
      <div className="p-5 border-b border-slate-200 dark:border-slate-800 flex flex-col lg:flex-row lg:items-center justify-between gap-3">
        <div>
          <div className="flex items-center gap-2">
            <Cloud className="w-4 h-4 text-blue-700 dark:text-blue-400" aria-hidden="true" />
            <h2 className="font-display text-base font-semibold text-slate-900 dark:text-slate-100">
              Private Cloud &amp; Device Backup
            </h2>
          </div>
          <p className="text-xs text-slate-500 dark:text-slate-400 mt-0.5">
            Locked on-device with AES-256-GCM before saving to Google Drive, OneDrive, Dropbox, or any cloud app installed on your phone.
          </p>
        </div>

        <div className="text-xs font-mono tabular-nums text-slate-600 dark:text-slate-400 shrink-0">
          {lastBackupAtMs ? (
            <span className="inline-flex items-center gap-1.5 text-emerald-700 dark:text-emerald-400">
              <CheckCircle2 className="w-3.5 h-3.5" aria-hidden="true" />
              <span>Last backup: {formatFullDateTime(lastBackupAtMs)}</span>
            </span>
          ) : (
            <span>No backup saved yet</span>
          )}
        </div>
      </div>

      <div className="p-5 space-y-5">
        {/* Destination Provider Picker */}
        <div>
          <p className="text-xs font-semibold text-slate-700 dark:text-slate-300 mb-2.5">
            1. Choose where to store your encrypted backup
          </p>
          <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-2.5">
            {CLOUD_BACKUP_PROVIDERS.map((provider) => {
              const active = preferredProvider === provider.id;
              return (
                <button
                  key={provider.id}
                  type="button"
                  onClick={() => onChangeProvider(provider.id)}
                  aria-pressed={active}
                  className={`text-left p-3 rounded-lg border transition-colors ${
                    active
                      ? 'bg-blue-50/80 border-blue-300 text-slate-900 dark:bg-blue-950/40 dark:border-blue-700 dark:text-slate-100'
                      : 'bg-slate-50/70 border-slate-200 text-slate-700 hover:bg-slate-100 dark:bg-slate-950 dark:border-slate-800 dark:text-slate-300 dark:hover:bg-slate-800/70'
                  }`}
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-xs font-semibold">{provider.label}</span>
                    {provider.id === 'device_picker' ? (
                      <HardDrive className="w-3.5 h-3.5 text-slate-400 shrink-0" aria-hidden="true" />
                    ) : (
                      <Cloud className="w-3.5 h-3.5 text-blue-600 dark:text-blue-400 shrink-0" aria-hidden="true" />
                    )}
                  </div>
                  <p className="mt-1 text-[11px] text-slate-500 dark:text-slate-400 leading-snug">
                    {provider.subtitle}
                  </p>
                </button>
              );
            })}
          </div>
        </div>

        {/* Passphrase + Save/Restore Controls */}
        <div className="grid grid-cols-1 lg:grid-cols-[1fr_auto] gap-4 items-end pt-2 border-t border-slate-100 dark:border-slate-800">
          <div>
            <label
              htmlFor="backup-passphrase"
              className="block text-xs font-semibold text-slate-700 dark:text-slate-300 mb-1.5"
            >
              2. Backup lock passphrase (never leaves your device)
            </label>
            <div className="relative max-w-md">
              <Lock
                className="w-4 h-4 text-slate-400 absolute left-3 top-1/2 -translate-y-1/2 pointer-events-none"
                aria-hidden="true"
              />
              <input
                id="backup-passphrase"
                type={showPassphrase ? 'text' : 'password'}
                value={passphrase}
                onChange={(e) => {
                  setPassphrase(e.target.value);
                  dispatch({ type: 'SET_ERROR', message: null });
                }}
                placeholder="At least 6 characters (e.g. snipt-home-2026)"
                className="w-full pl-9 pr-10 py-2 text-sm bg-slate-50 dark:bg-slate-950 border border-slate-300 dark:border-slate-700 rounded-lg text-slate-900 dark:text-slate-100 placeholder:text-slate-400 focus:outline-none focus:ring-2 focus:ring-blue-600"
              />
              <button
                type="button"
                onClick={() => setShowPassphrase((v) => !v)}
                aria-label={showPassphrase ? 'Hide backup passphrase' : 'Show backup passphrase'}
                className="absolute right-2 top-1/2 -translate-y-1/2 p-1 text-slate-500 hover:text-slate-800 dark:hover:text-slate-200"
              >
                {showPassphrase ? (
                  <EyeOff className="w-4 h-4" aria-hidden="true" />
                ) : (
                  <Eye className="w-4 h-4" aria-hidden="true" />
                )}
              </button>
            </div>
            <p className="mt-1.5 text-[11px] text-slate-500 dark:text-slate-400">
              Android SAF target:{' '}
              <span className="font-mono text-slate-700 dark:text-slate-300">
                {selectedProviderMeta.androidSafHint}
              </span>{' '}
              · Zero cloud servers or accounts required.
            </p>
            <p className="mt-1 text-[11px] text-slate-500 dark:text-slate-400">
              Vault conversations stay encrypted inside the backup. Reading them after restore requires the original Snipt vault key on this phone.
            </p>
          </div>

          <div className="flex flex-wrap items-center gap-2.5">
            {!readOnly && (
            <button
              type="button"
              onClick={handleCreateBackup}
              disabled={ui.busy || nativePicker === null}
              className="inline-flex items-center gap-1.5 px-4 py-2 text-xs font-semibold text-white bg-blue-700 hover:bg-blue-800 disabled:opacity-50 dark:bg-blue-600 dark:hover:bg-blue-500 rounded-lg transition-colors whitespace-nowrap"
            >
              <Download className="w-3.5 h-3.5" aria-hidden="true" />
              <span>
                {ui.busy ? 'Encrypting...' : 'Create Encrypted Backup (.mysms.enc)'}
              </span>
            </button>
            )}

            <button
              type="button"
              onClick={handleRestoreClick}
              disabled={ui.busy || nativePicker === null}
              className="inline-flex items-center gap-1.5 px-3.5 py-2 text-xs font-medium text-slate-700 dark:text-slate-200 bg-slate-100 hover:bg-slate-200 disabled:opacity-50 dark:bg-slate-800 dark:hover:bg-slate-700 rounded-lg transition-colors whitespace-nowrap"
            >
              <Upload className="w-3.5 h-3.5" aria-hidden="true" />
              <span>Restore Backup</span>
            </button>

            {onImportMissing && (
              <button
                type="button"
                onClick={handleImportMissing}
                disabled={ui.busy}
                title="Re-imports phone inbox messages Snipt never stored. Messages you deleted in Snipt stay deleted."
                className="inline-flex items-center gap-1.5 px-3.5 py-2 text-xs font-medium text-slate-700 dark:text-slate-200 bg-slate-100 hover:bg-slate-200 disabled:opacity-50 dark:bg-slate-800 dark:hover:bg-slate-700 rounded-lg transition-colors whitespace-nowrap"
              >
                <Download className="w-3.5 h-3.5" aria-hidden="true" />
                <span>Import missing messages</span>
              </button>
            )}

            <input
              ref={fileInputRef}
              type="file"
              accept=".enc,.json,application/octet-stream,application/json"
              onChange={handleFileSelected}
              aria-label="Choose encrypted Snipt backup file to restore"
              className="sr-only"
            />
          </div>
        </div>

        {nativePicker === null && (
          <p className="text-[11px] text-slate-500 dark:text-slate-400">Starting up…</p>
        )}

        {readOnly && (
          <p className="text-[11px] text-slate-500 dark:text-slate-400">
            This device is a read-only viewer: restore the encrypted backup you made with Snipt on your phone.
          </p>
        )}

        <RestoreStatusPanels
          state={ui}
          vaultPin={vaultPin}
          onChangeVaultPin={setVaultPin}
          onConfirmUnlock={() => void handleVaultRestoreConfirm()}
          onCancelRestore={handleVaultRestoreCancel}
          onOpenVault={onOpenVault}
        />
      </div>
    </section>
  );
}

export function RestoreStatusPanels({
  state,
  vaultPin,
  onChangeVaultPin,
  onConfirmUnlock,
  onCancelRestore,
  onOpenVault,
}: {
  state: RestoreUiState;
  vaultPin: string;
  onChangeVaultPin: (pin: string) => void;
  onConfirmUnlock: () => void;
  onCancelRestore: () => void;
  onOpenVault?: () => void;
}) {
  return (
    <>
      {state.errorMessage && (
        <div
          role="alert"
          className="px-3.5 py-2.5 text-xs font-medium text-red-700 dark:text-red-300 bg-red-50 dark:bg-red-950/40 border border-red-200 dark:border-red-900/60 rounded-lg flex flex-wrap items-center justify-between gap-2"
        >
          <span>{state.errorMessage}</span>
          {state.showOpenVault && onOpenVault && (
            <button
              type="button"
              onClick={onOpenVault}
              className="shrink-0 px-2.5 py-1 text-xs font-semibold text-red-800 dark:text-red-200 bg-white dark:bg-slate-900 border border-red-300 dark:border-red-800 rounded-md hover:bg-red-100/60 dark:hover:bg-red-900/40"
            >
              Open Vault
            </button>
          )}
        </div>
      )}

      {state.statusMessage && (
        <p
          role="status"
          className="px-3.5 py-2.5 text-xs font-medium text-emerald-800 dark:text-emerald-300 bg-emerald-50 dark:bg-emerald-950/40 border border-emerald-200 dark:border-emerald-900/60 rounded-lg"
        >
          {state.statusMessage}
        </p>
      )}

      {state.vaultRestore && (
        <div className="p-4 rounded-xl border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-950 space-y-3">
          <p className="text-xs font-semibold text-slate-800 dark:text-slate-200">
            Unlock Vault{state.vaultRestore.name ? ` to finish restoring ${state.vaultRestore.name}` : ''}
          </p>
          <div className="flex flex-wrap items-center gap-2">
            {state.vaultRestore.mode === 'pin' && (
              <input
                autoComplete="off"
                aria-label="Vault PIN"
                type="password"
                inputMode="numeric"
                pattern="[0-9]{6,32}"
                maxLength={32}
                value={vaultPin}
                onChange={(e) => onChangeVaultPin(e.target.value)}
                className="w-28 rounded-lg border border-slate-300 dark:border-slate-600 bg-white dark:bg-slate-900 px-2.5 py-2 text-sm text-slate-900 dark:text-slate-100"
              />
            )}
            <button
              type="button"
              disabled={state.busy || (state.vaultRestore.mode === 'pin' && vaultPin.length < 6)}
              onClick={onConfirmUnlock}
              className="snipt-accent-bg snipt-accent-on-solid rounded-lg px-3.5 py-2 text-xs font-semibold disabled:opacity-50"
            >
              {state.vaultRestore.mode === 'pin' ? 'Unlock and restore' : 'Unlock with device screen lock and restore'}
            </button>
            <button
              type="button"
              disabled={state.busy}
              onClick={onCancelRestore}
              className="px-3 py-2 text-xs font-medium text-slate-700 dark:text-slate-300"
            >
              Cancel
            </button>
          </div>
        </div>
      )}
    </>
  );
}
