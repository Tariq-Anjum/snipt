import { backupRestoreResume } from './backup';
import { messagesPage } from './messages';
import { getThread, setThreadsVaulted, vaultThreadIds, type VaultMoveOutcome } from './threads';
import { cleanLegacyTrades } from '../engine/legacyPortfolio';
import { biometricUnlock, vaultKey, vaultLock, vaultPin, vaultReset, vaultRestoreBegin, vaultRestoreCancel } from './telephony';
import type {
  AttachmentMeta,
  Capabilities,
  NativeVaultResult,
  RestoreReport,
  ThreadRow,
} from './types';

export interface VaultConversation {
  id: number;
  title: string;
  address: string;
  messages: Array<{ id: number; body: string; timestampMs?: number; outgoing: boolean; attachments: AttachmentMeta[] }>;
  unavailable?: boolean;
}

export type VaultPlatform = Capabilities['platform'];
type VaultMode = 'biometric' | 'pin';
const STORAGE_KEY = 'snipt-manual-vault-v1';

/** A vault failure; `code` is the native error code (`vault_key_invalidated` when the device key is gone). */
export class VaultError extends Error {
  constructor(message: string, readonly code?: string) {
    super(message);
  }
}

export const KEY_INVALIDATED = 'vault_key_invalidated';
/** Reset on a phone with no screen lock needs the vault PIN. */
export const PIN_REQUIRED = 'vault_pin_required';

export function configureVault(platform: VaultPlatform, mode: VaultMode, pin = '') {
  return mode === 'pin'
    ? vaultPin(platform, pin, true)
    : biometricUnlock(platform, 'Set up your Snipt Vault', true);
}

export async function unlockVault(platform: VaultPlatform, mode: VaultMode, pin: string, attemptId?: number) {
  const status = await vaultKey(platform);
  if (status.errorCode === KEY_INVALIDATED) throw new VaultError(status.error ?? 'The vault key is no longer valid.', KEY_INVALIDATED);
  if (!status.configured && mode === 'pin') throw new Error('Set a PIN in Vault settings first.');
  if (status.mode && status.mode !== mode) throw new Error('Verify your lock type in Vault settings.');
  const result = mode === 'pin'
    ? await vaultPin(platform, pin, false, attemptId)
    : await biometricUnlock(platform, 'Unlock your Snipt Vault', !status.configured, attemptId);
  if (!result.ok) throw new VaultError(result.error || 'Vault unlock was cancelled.', result.errorCode);
}

export const lockNativeVault = (platform: VaultPlatform) => vaultLock(platform);
export const beginRestoreAttempt = (platform: VaultPlatform) => vaultRestoreBegin(platform);
export const cancelRestoreAttempt = (platform: VaultPlatform, attemptId?: number) =>
  vaultRestoreCancel(platform, attemptId);

export interface RestoreUnlockDeps {
  status: () => Promise<NativeVaultResult>;
  beginAttempt?: () => Promise<{ attemptId: number }>;
  cancelAttempt?: (attemptId?: number) => Promise<unknown>;
  unlock: (platform: VaultPlatform, mode: VaultMode, pin: string, attemptId?: number) => Promise<void>;
  resume: (proceed: boolean) => Promise<RestoreReport | null>;
  lock: (platform: VaultPlatform) => Promise<unknown>;
  onAttempt?: (attemptId: number) => void;
  isCancelled?: () => boolean;
}

const DEFAULT_RESTORE_UNLOCK_DEPS: RestoreUnlockDeps = {
  status: () => vaultKey('android'),
  beginAttempt: () => beginRestoreAttempt('android'),
  cancelAttempt: (attemptId) => cancelRestoreAttempt('android', attemptId),
  unlock: unlockVault,
  resume: backupRestoreResume,
  lock: lockNativeVault,
};

/** Restore flow (Android): unlock after the backup was picked, finish the held restore, then always lock again. */
export async function unlockAndResumeRestore(
  pin: string,
  deps: Partial<RestoreUnlockDeps> = {},
): Promise<RestoreReport | null> {
  const resolved: RestoreUnlockDeps = {
    ...DEFAULT_RESTORE_UNLOCK_DEPS,
    ...deps,
    beginAttempt: deps.unlock ? deps.beginAttempt : (deps.beginAttempt ?? DEFAULT_RESTORE_UNLOCK_DEPS.beginAttempt),
    cancelAttempt: deps.unlock ? deps.cancelAttempt : (deps.cancelAttempt ?? DEFAULT_RESTORE_UNLOCK_DEPS.cancelAttempt),
  };
  const status = await resolved.status();
  if (!status.configured) throw new Error('Set up the Vault in Vault settings first, then restore again.');
  if (resolved.isCancelled?.()) return null;
  const attemptId = resolved.beginAttempt ? (await resolved.beginAttempt()).attemptId : undefined;
  if (attemptId !== undefined) resolved.onAttempt?.(attemptId);
  if (resolved.isCancelled?.()) {
    if (attemptId !== undefined) await resolved.cancelAttempt?.(attemptId).catch(() => {});
    return null;
  }
  try {
    await resolved.unlock('android', status.mode === 'pin' ? 'pin' : 'biometric', pin, attemptId);
    if (resolved.isCancelled?.()) return null;
    return await resolved.resume(true);
  } finally {
    await resolved.lock('android').catch(() => {});
  }
}

/** Lock type to ask for in the restore unlock panel. */
export const restoreUnlockMode = async (): Promise<'pin' | 'biometric'> =>
  (await vaultKey('android')).mode === 'pin' ? 'pin' : 'biometric';

export async function copyConversation(thread: ThreadRow): Promise<VaultConversation> {
  const messages: VaultConversation['messages'] = [];
  let before = null;
  do {
    const page = await messagesPage(thread.threadId, before, 100);
    messages.push(...page.messages.map(({ sms, attachments }) => ({
      id: sms.id, body: sms.body, timestampMs: sms.timestampMs, outgoing: sms.isOutgoing, attachments: attachments ?? [],
    })));
    before = page.next;
  } while (before);
  if (!messages.length) throw new Error('This conversation is empty.');
  return { id: thread.threadId, title: thread.displayName, address: thread.sender, messages: messages.reverse() };
}

export async function loadVaultConversations(
  ids: number[],
  load: (threadId: number) => Promise<ThreadRow | null> = getThread,
  copy: (thread: ThreadRow) => Promise<VaultConversation> = copyConversation,
): Promise<VaultConversation[]> {
  const entries: VaultConversation[] = [];
  for (const id of ids) {
    const row = await load(id);
    if (!row) continue;
    try {
      entries.push(await copy(row));
    } catch (error) {
      if (!String(error).includes('vault_original_key_needed')) throw error;
      entries.push({ id, title: row.displayName, address: row.sender, messages: [], unavailable: true });
    }
  }
  return entries;
}

export async function openVault() {
  localStorage.removeItem(STORAGE_KEY);
  return loadVaultConversations(await vaultThreadIds());
}

export function vaultCleanupWarnings(moved: VaultMoveOutcome): string[] {
  const warnings: string[] = [];
  if (moved.databaseCleanupFailed) warnings.push('Snipt could not erase old database copies. Lock and reopen the Vault to retry.');
  if (moved.notificationCleanupFailed) warnings.push('Old notifications may still show these messages. Clear them from the notification shade.');
  if (moved.widgetCleanupFailed) warnings.push('The home-screen widget may still show these messages. Remove and re-add it to clear the preview.');
  return warnings;
}

export async function saveToVault(threadIds: number[]): Promise<string[]> {
  const moved = await setThreadsVaulted(threadIds, true);
  const warnings = vaultCleanupWarnings(moved);
  try {
    if (moved.messageIds.length) cleanLegacyTrades(localStorage, moved.messageIds);
  } catch {
    warnings.push('Snipt could not clear older stock copies from its browser storage.');
  }
  return warnings;
}

export async function removeFromVault(threadId: number): Promise<string[]> {
  return vaultCleanupWarnings(await setThreadsVaulted([threadId], false));
}

export async function resetVault(platform: VaultPlatform, pin = ''): Promise<boolean> {
  const result = await vaultReset(platform, pin);
  if (!result.ok) {
    // A refusal (PIN needed, wrong PIN, no screen lock) carries a message; a dismissed dialog does not.
    if (result.error) throw new VaultError(result.error, result.errorCode);
    return false;
  }
  localStorage.removeItem(STORAGE_KEY);
  return true;
}
