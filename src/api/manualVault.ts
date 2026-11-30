import { messagesPage } from './messages';
import { getThread, setThreadsVaulted, vaultThreadIds } from './threads';
import { biometricUnlock, vaultKey, vaultLock, vaultPin, vaultReset } from './telephony';
import type { AttachmentMeta, Capabilities, ThreadRow } from './types';

export interface VaultConversation {
  id: number;
  title: string;
  address: string;
  messages: Array<{ id: number; body: string; outgoing: boolean; attachments: AttachmentMeta[] }>;
  unavailable?: boolean;
}

type VaultPlatform = Capabilities['platform'];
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

export async function unlockVault(platform: VaultPlatform, mode: VaultMode, pin: string) {
  const status = await vaultKey(platform);
  if (status.errorCode === KEY_INVALIDATED) throw new VaultError(status.error ?? 'The vault key is no longer valid.', KEY_INVALIDATED);
  if (!status.configured && mode === 'pin') throw new Error('Set a PIN in Vault settings first.');
  if (status.mode && status.mode !== mode) throw new Error('Verify your lock type in Vault settings.');
  const result = mode === 'pin'
    ? await vaultPin(platform, pin, false)
    : await biometricUnlock(platform, 'Unlock your Snipt Vault', !status.configured);
  if (!result.ok) throw new VaultError(result.error || 'Vault unlock was cancelled.', result.errorCode);
}

export const lockNativeVault = (platform: VaultPlatform) => vaultLock(platform);

export async function copyConversation(thread: ThreadRow): Promise<VaultConversation> {
  const messages: VaultConversation['messages'] = [];
  let before = null;
  do {
    const page = await messagesPage(thread.threadId, before, 100);
    messages.push(...page.messages.map(({ sms, attachments }) => ({
      id: sms.id, body: sms.body, outgoing: sms.isOutgoing, attachments: attachments ?? [],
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

export const CLEANUP_WARNING =
  'Moved to the Vault, but old notifications or the home-screen widget may still show these messages. Clear them from the notification shade and remove or re-add the widget.';

export async function saveToVault(threadIds: number[], onWarning: (message: string) => void) {
  const moved = await setThreadsVaulted(threadIds, true);
  if (moved.cleanupFailed) onWarning(CLEANUP_WARNING);
  return openVault();
}

export async function removeFromVault(entries: VaultConversation[], threadId: number) {
  await setThreadsVaulted([threadId], false);
  return entries.filter((entry) => entry.id !== threadId);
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
