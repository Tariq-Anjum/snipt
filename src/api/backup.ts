import { AmbiguousTradeSourceError, call } from './core';
import type { BackupFile, DuplicateCandidate, RestoreReport } from './types';

export { AmbiguousTradeSourceError, type DuplicateCandidate };

export const backupCreate = (passphrase: string): Promise<BackupFile> =>
  call('backup_create', { passphrase });

export const backupRestore = (content: string, passphrase: string): Promise<RestoreReport> =>
  call('backup_restore', { content, passphrase });

export interface BackupSaved {
  cancelled: boolean;
  filename: string;
  messageCount: number;
  /** Messages of Vault conversations left out because the Vault was locked. */
  vaultExcluded?: number;
}

export interface BackupRestored {
  cancelled: boolean;
  name: string;
  needsUnlock?: boolean;
  report: RestoreReport | null;
}

/**
 * Native save: encrypts in the core, then opens the SAF create-document
 * picker (Android) or a save dialog (Linux). The ciphertext never reaches JS.
 */
export const backupSave = (passphrase: string): Promise<BackupSaved> =>
  call('backup_save', { passphrase });

/** Native restore: open-document picker / file dialog, decrypt in the core. */
export const backupRestorePicked = (passphrase: string): Promise<BackupRestored> =>
  call('backup_restore_picked', { passphrase });

/** Finish (proceed=true) or drop (proceed=false) a held restore after vault unlock or duplicate delete. */
export const backupRestoreResume = (proceed: boolean): Promise<RestoreReport | null> =>
  call('backup_restore_resume', { proceed });

/** Verify the held restore is unexpired, delete one duplicate candidate, and retry in one native call. */
export const restoreDeleteCandidate = (restoreId: number, candidateId: number): Promise<RestoreReport | null> =>
  call('restore_delete_candidate', { restoreId, candidateId });

/** Dev-browser fallback "save": browser download of the encrypted string. */
export function downloadText(filename: string, content: string): void {
  const blob = new Blob([content], { type: 'application/octet-stream' });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  a.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 10_000);
}
