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
import { useEffect, useRef, useState, type ChangeEvent } from 'react';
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
  type DuplicateCandidate,
  type RestoreReport,
} from '../api';
import {
  deleteDuplicateAndRetry,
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
}

const MAX_BACKUP_FILE_BYTES = 64 * 1024 * 1024;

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
}: CloudBackupSectionProps) {
  const [passphrase, setPassphrase] = useState('');
  const [showPassphrase, setShowPassphrase] = useState(false);
  const [busy, setBusy] = useState(false);
  const [statusMessage, setStatusMessage] = useState<string | null>(null);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);
  const [vaultRestore, setVaultRestore] = useState<{ name: string; mode: 'pin' | 'biometric' } | null>(null);
  const [vaultPin, setVaultPin] = useState('');
  const [duplicateChoice, setDuplicateChoice] = useState<{
    name: string;
    candidates: DuplicateCandidate[];
    unlocked: boolean;
  } | null>(null);
  const [confirmDelete, setConfirmDelete] = useState<DuplicateCandidate | null>(null);
  const pendingRef = useRef(false);
  const restoreUnlockedRef = useRef(false);
  pendingRef.current = vaultRestore !== null || duplicateChoice !== null;
  restoreUnlockedRef.current = duplicateChoice?.unlocked === true;
  const fileInputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    const clearUnlockedOnHide = () => {
      if (!restoreUnlockedRef.current) return;
      setDuplicateChoice(null);
      setConfirmDelete(null);
      void lockNativeVault('android').catch(() => {});
      void backupRestoreResume(false).catch(() => {});
    };
    const onVisibility = () => { if (document.hidden) clearUnlockedOnHide(); };
    document.addEventListener('visibilitychange', onVisibility);
    window.addEventListener('pagehide', clearUnlockedOnHide);
    return () => {
      document.removeEventListener('visibilitychange', onVisibility);
      window.removeEventListener('pagehide', clearUnlockedOnHide);
      if (restoreUnlockedRef.current) void lockNativeVault('android').catch(() => {});
      if (pendingRef.current) void backupRestoreResume(false).catch(() => {});
    };
  }, []);

  const selectedProviderMeta =
    CLOUD_BACKUP_PROVIDERS.find((p) => p.id === preferredProvider) ??
    CLOUD_BACKUP_PROVIDERS[0];

  const handleCreateBackup = async () => {
    setErrorMessage(null);
    setStatusMessage(null);

    if (passphrase.trim().length < 6) {
      setErrorMessage(
        'Enter a backup passphrase of at least 6 characters to lock your archive.'
      );
      return;
    }

    if (nativePicker === null) return;
    setBusy(true);
    try {
      if (nativePicker) {
        // The system picker lists the installed cloud apps (Drive, OneDrive,
        // Dropbox, ...) and local folders; the provider card is a hint only.
        const saved = await backupSave(passphrase);
        if (saved.cancelled) {
          setStatusMessage('Backup cancelled: nothing was saved.');
        } else {
          onBackupSuccess(Date.now());
          setStatusMessage(
            `Encrypted ${saved.messageCount.toLocaleString('en-IN')} messages with AES-256-GCM and saved ${saved.filename}.${vaultBackupNote(saved.vaultExcluded)}`
          );
        }
      } else {
        const file = await backupCreate(passphrase);
        downloadText(file.filename, file.content);
        onBackupSuccess(Date.now());
        setStatusMessage(
          `Encrypted ${file.messageCount.toLocaleString('en-IN')} messages with AES-256-GCM into ${file.filename} (ready for ${selectedProviderMeta.label}).${vaultBackupNote(file.vaultExcluded)}`
        );
      }
    } catch (err) {
      setErrorMessage(
        err instanceof Error ? err.message : 'Failed to create encrypted backup.'
      );
    } finally {
      // The passphrase is only needed for this call.
      setPassphrase('');
      setShowPassphrase(false);
      setBusy(false);
    }
  };

  const handleRestoreClick = () => {
    setErrorMessage(null);
    setStatusMessage(null);
    if (nativePicker === null) return;
    if (!passphrase.trim()) {
      setErrorMessage(
        'Enter the passphrase that locked your .mysms.enc file before choosing it.'
      );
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
    setErrorMessage(null);
    setStatusMessage(null);
    setBusy(true);
    try {
      const n = await onImportMissing();
      setStatusMessage(
        n > 0
          ? `Imported ${n.toLocaleString('en-IN')} phone messages Snipt had not stored.`
          : 'Nothing to import: every phone inbox message is already in Snipt (or was deleted here).'
      );
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : 'Could not read the phone inbox.');
    } finally {
      setBusy(false);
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

  const handleRestoreNative = async () => {
    setBusy(true);
    try {
      const r = await backupRestorePicked(passphrase);
      if (r.needsUnlock) {
        setVaultRestore({ name: r.name, mode: await restoreUnlockMode() });
        setStatusMessage(
          'Some messages in this backup are already in your Vault. Unlock the Vault to finish restoring. Nothing has been restored yet.'
        );
      } else if (r.cancelled || !r.report) {
        setStatusMessage('Restore cancelled: no file was chosen.');
      } else {
        onRestored(r.report);
        setStatusMessage(restoredMessage(r.report, r.name));
      }
    } catch (err) {
      if (err instanceof AmbiguousTradeSourceError) {
        setDuplicateChoice({ name: '', candidates: err.candidates, unlocked: false });
        setErrorMessage(err.message);
      } else {
        setErrorMessage(wrongPassphraseHint(err));
      }
    } finally {
      setPassphrase('');
      setShowPassphrase(false);
      setBusy(false);
    }
  };

  const handleVaultRestoreConfirm = async () => {
    if (!vaultRestore) return;
    const restoreName = vaultRestore.name;
    setErrorMessage(null);
    setStatusMessage(null);
    setBusy(true);
    try {
      const report = await unlockAndResumeRestore(vaultPin);
      if (report) {
        onRestored(report);
        setStatusMessage(restoredMessage(report, restoreName));
        setVaultRestore(null);
      } else {
        setErrorMessage('The Vault locked again before the restore finished. Try again.');
      }
    } catch (err) {
      if (err instanceof AmbiguousTradeSourceError) {
        setVaultRestore(null);
        setDuplicateChoice({ name: restoreName, candidates: err.candidates, unlocked: true });
        setErrorMessage(err.message);
      } else {
        const message = err instanceof Error ? err.message : 'Could not unlock the Vault.';
        setErrorMessage(message);
        if (message.includes('Choose the backup again')) {
          setVaultRestore(null);
        }
      }
    } finally {
      setVaultPin('');
      setBusy(false);
    }
  };

  const handleVaultRestoreCancel = () => {
    void backupRestoreResume(false).catch(() => {});
    if (duplicateChoice?.unlocked) void lockNativeVault('android').catch(() => {});
    setVaultRestore(null);
    setVaultPin('');
    setDuplicateChoice(null);
    setConfirmDelete(null);
    setErrorMessage(null);
    setStatusMessage('Restore cancelled: nothing was restored.');
  };

  const handleConfirmDeleteCandidate = async (candidate: DuplicateCandidate) => {
    if (!duplicateChoice) return;
    const { name: restoreName, unlocked } = duplicateChoice;
    setConfirmDelete(null);
    setErrorMessage(null);
    setStatusMessage(null);
    setBusy(true);
    try {
      const report = await deleteDuplicateAndRetry(candidate.messageId, unlocked);
      if (report) {
        onRestored(report);
        setStatusMessage(restoredMessage(report, restoreName));
        setDuplicateChoice(null);
      } else {
        setDuplicateChoice(null);
        setVaultRestore({ name: restoreName, mode: await restoreUnlockMode() });
        setStatusMessage(
          'Some messages in this backup are already in your Vault. Unlock the Vault to finish restoring. Nothing has been restored yet.'
        );
      }
    } catch (err) {
      if (err instanceof AmbiguousTradeSourceError) {
        setDuplicateChoice({ name: restoreName, candidates: err.candidates, unlocked });
        setErrorMessage(err.message);
      } else {
        const message = err instanceof Error ? err.message : 'Restore failed.';
        setErrorMessage(message);
        if (message.includes('Choose the backup again')) {
          setDuplicateChoice(null);
        }
      }
    } finally {
      setBusy(false);
    }
  };

  const handleFileSelected = async (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = '';
    if (!file) return;

    setBusy(true);
    setErrorMessage(null);
    setStatusMessage(null);

    try {
      // Refuse oversized files before reading them into memory (the core's
      // own cap applies after IPC; the Android picker uses the same limit).
      if (file.size > MAX_BACKUP_FILE_BYTES) {
        throw new Error('Backup file is too large (over 64 MiB).');
      }
      const text = await file.text();
      const report = await backupRestore(text, passphrase);
      onRestored(report);
      setStatusMessage(restoredMessage(report, file.name));
    } catch (err) {
      setErrorMessage(wrongPassphraseHint(err));
    } finally {
      setPassphrase('');
      setShowPassphrase(false);
      setBusy(false);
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
                  setErrorMessage(null);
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
              disabled={busy || nativePicker === null}
              className="inline-flex items-center gap-1.5 px-4 py-2 text-xs font-semibold text-white bg-blue-700 hover:bg-blue-800 disabled:opacity-50 dark:bg-blue-600 dark:hover:bg-blue-500 rounded-lg transition-colors whitespace-nowrap"
            >
              <Download className="w-3.5 h-3.5" aria-hidden="true" />
              <span>
                {busy ? 'Encrypting...' : 'Create Encrypted Backup (.mysms.enc)'}
              </span>
            </button>
            )}

            <button
              type="button"
              onClick={handleRestoreClick}
              disabled={busy || nativePicker === null}
              className="inline-flex items-center gap-1.5 px-3.5 py-2 text-xs font-medium text-slate-700 dark:text-slate-200 bg-slate-100 hover:bg-slate-200 disabled:opacity-50 dark:bg-slate-800 dark:hover:bg-slate-700 rounded-lg transition-colors whitespace-nowrap"
            >
              <Upload className="w-3.5 h-3.5" aria-hidden="true" />
              <span>Restore Backup</span>
            </button>

            {onImportMissing && (
              <button
                type="button"
                onClick={handleImportMissing}
                disabled={busy}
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

        {errorMessage && (
          <p
            role="alert"
            className="px-3.5 py-2.5 text-xs font-medium text-red-700 dark:text-red-300 bg-red-50 dark:bg-red-950/40 border border-red-200 dark:border-red-900/60 rounded-lg"
          >
            {errorMessage}
          </p>
        )}

        {statusMessage && (
          <p
            role="status"
            className="px-3.5 py-2.5 text-xs font-medium text-emerald-800 dark:text-emerald-300 bg-emerald-50 dark:bg-emerald-950/40 border border-emerald-200 dark:border-emerald-900/60 rounded-lg"
          >
            {statusMessage}
          </p>
        )}

        {vaultRestore && (
          <div className="p-4 rounded-xl border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-950 space-y-3">
            <p className="text-xs font-semibold text-slate-800 dark:text-slate-200">
              Unlock Vault{vaultRestore.name ? ` to finish restoring ${vaultRestore.name}` : ''}
            </p>
            <div className="flex flex-wrap items-center gap-2">
              {vaultRestore.mode === 'pin' && (
                <input
                  autoComplete="off"
                  aria-label="Vault PIN"
                  type="password"
                  inputMode="numeric"
                  pattern="[0-9]{6,32}"
                  maxLength={32}
                  value={vaultPin}
                  onChange={(e) => setVaultPin(e.target.value)}
                  className="w-28 rounded-lg border border-slate-300 dark:border-slate-600 bg-white dark:bg-slate-900 px-2.5 py-2 text-sm text-slate-900 dark:text-slate-100"
                />
              )}
              <button
                type="button"
                disabled={busy || (vaultRestore.mode === 'pin' && vaultPin.length < 6)}
                onClick={() => void handleVaultRestoreConfirm()}
                className="snipt-accent-bg snipt-accent-on-solid rounded-lg px-3.5 py-2 text-xs font-semibold disabled:opacity-50"
              >
                {vaultRestore.mode === 'pin' ? 'Unlock and restore' : 'Unlock with device screen lock and restore'}
              </button>
              <button
                type="button"
                disabled={busy}
                onClick={handleVaultRestoreCancel}
                className="px-3 py-2 text-xs font-medium text-slate-700 dark:text-slate-300"
              >
                Cancel
              </button>
            </div>
          </div>
        )}

        {duplicateChoice && (
          <DuplicateCandidateChooser
            candidates={duplicateChoice.candidates}
            unlocked={duplicateChoice.unlocked}
            busy={busy}
            confirmDelete={confirmDelete}
            onRequestDelete={setConfirmDelete}
            onConfirmDelete={(c) => void handleConfirmDeleteCandidate(c)}
            onCancelDelete={() => setConfirmDelete(null)}
            onCancelRestore={handleVaultRestoreCancel}
          />
        )}
      </div>
    </section>
  );
}

export function DuplicateCandidateChooser({
  candidates,
  unlocked,
  busy,
  confirmDelete,
  onRequestDelete,
  onConfirmDelete,
  onCancelDelete,
  onCancelRestore,
}: {
  candidates: DuplicateCandidate[];
  unlocked: boolean;
  busy: boolean;
  confirmDelete: DuplicateCandidate | null;
  onRequestDelete: (candidate: DuplicateCandidate) => void;
  onConfirmDelete: (candidate: DuplicateCandidate) => void;
  onCancelDelete: () => void;
  onCancelRestore: () => void;
}) {
  return (
    <div className="p-4 rounded-xl border border-amber-300 dark:border-amber-800 bg-amber-50/60 dark:bg-amber-950/30 space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p className="text-xs font-semibold text-slate-900 dark:text-slate-100">
          Choose a duplicate message to delete, then restore will retry automatically
        </p>
        <button
          type="button"
          disabled={busy}
          onClick={onCancelRestore}
          className="text-xs font-medium text-slate-700 dark:text-slate-300 underline"
        >
          Cancel restore
        </button>
      </div>

      <ul className="space-y-2">
        {candidates.map((c) => {
          const hidden = c.vaulted && !unlocked;
          return (
            <li
              key={c.messageId}
              className="p-3 rounded-lg border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 flex flex-col sm:flex-row sm:items-center justify-between gap-2"
            >
              <div className="space-y-0.5 text-xs min-w-0">
                <div className="font-semibold text-slate-800 dark:text-slate-200">
                  Thread #{c.threadId} · {hidden ? 'Vault message' : c.sender} · {formatFullDateTime(c.timestampMs)}
                </div>
                <p className="text-slate-600 dark:text-slate-300 break-words">
                  {hidden ? 'Unlock the Vault to preview this message.' : (c.preview || '(No message text)')}
                </p>
                <p className="text-[11px] text-slate-500 dark:text-slate-400">
                  {c.attachmentCount} {c.attachmentCount === 1 ? 'attachment' : 'attachments'}
                  {c.vaulted ? ' · In Vault' : ''}
                </p>
              </div>
              <button
                type="button"
                disabled={busy}
                onClick={() => onRequestDelete(c)}
                className="shrink-0 px-3 py-1.5 text-xs font-semibold text-red-700 dark:text-red-300 border border-red-200 dark:border-red-800 rounded-lg hover:bg-red-50 dark:hover:bg-red-950/40 disabled:opacity-50"
              >
                Delete this copy
              </button>
            </li>
          );
        })}
      </ul>

      {confirmDelete && (
        <div
          role="alertdialog"
          aria-modal="true"
          aria-label="Delete duplicate message"
          className="p-3.5 rounded-xl border border-red-300 dark:border-red-800 bg-white dark:bg-slate-900 space-y-2.5"
        >
          <p className="text-xs font-bold text-slate-900 dark:text-slate-100">
            Delete duplicate message in Thread #{confirmDelete.threadId}?
          </p>
          <p className="text-xs text-slate-600 dark:text-slate-300">
            This deletes the selected copy ({confirmDelete.vaulted && !unlocked ? 'Vault message' : confirmDelete.sender}, {confirmDelete.attachmentCount}{' '}
            {confirmDelete.attachmentCount === 1 ? 'attachment' : 'attachments'}) and retries the restore.
          </p>
          <div className="flex flex-wrap gap-2">
            <button
              type="button"
              disabled={busy}
              onClick={() => onConfirmDelete(confirmDelete)}
              className="px-3 py-1.5 text-xs font-semibold text-white bg-red-600 hover:bg-red-700 rounded-lg disabled:opacity-50"
            >
              Delete and retry restore
            </button>
            <button
              type="button"
              disabled={busy}
              onClick={onCancelDelete}
              className="px-3 py-1.5 text-xs font-medium text-slate-700 dark:text-slate-300 border border-slate-300 dark:border-slate-700 rounded-lg"
            >
              Keep both
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
