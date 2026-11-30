import { messagesPage } from './messages';
import { getThread, setThreadsVaulted, vaultThreadIds } from './threads';
import { biometricUnlock, vaultCrypt, vaultKey, vaultLock, vaultPin, vaultReset } from './telephony';
import type { Capabilities, ThreadRow } from './types';

/**
 * The manual vault MOVES conversations: saving hides the thread from the inbox, search, tab counts, widgets
 * and reminders (store vault membership, `set_threads_vaulted`) and keeps an encrypted copy here; removing
 * from the vault puts the thread back. The messages themselves stay in the database, so the encrypted copy
 * is only a cache: it is rebuilt from the database whenever it is missing, stale or cannot be opened.
 */
export interface VaultConversation {
  id: number;
  title: string;
  messages: Array<{ id: number; body: string; outgoing: boolean }>;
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

async function crypt(platform: VaultPlatform, value: string, decrypt: boolean) {
  const result = await vaultCrypt(platform, value, decrypt);
  if (!result.ok || typeof result.value !== 'string') throw new VaultError(result.error || 'The vault is locked.', result.errorCode);
  return result.value;
}

/** The saved copy; empty when none exists. Throws when it cannot be opened with this device's key. */
export async function readVault(platform: VaultPlatform): Promise<VaultConversation[]> {
  const stored = localStorage.getItem(STORAGE_KEY);
  return stored ? JSON.parse(await crypt(platform, stored, true)) : [];
}

export async function writeVault(platform: VaultPlatform, entries: VaultConversation[]) {
  if (!entries.length) {
    localStorage.removeItem(STORAGE_KEY);
    return;
  }
  localStorage.setItem(STORAGE_KEY, await crypt(platform, JSON.stringify(entries), false));
}

export async function copyConversation(thread: ThreadRow): Promise<VaultConversation> {
  const messages: VaultConversation['messages'] = [];
  let before = null;
  do {
    const page = await messagesPage(thread.threadId, before, 100);
    messages.push(...page.messages.map(({ sms }) => ({ id: sms.id, body: sms.body, outgoing: sms.isOutgoing })));
    before = page.next;
  } while (before);
  if (!messages.length) throw new Error('This conversation is empty.');
  return { id: thread.threadId, title: thread.displayName, messages: messages.reverse() };
}

/**
 * Makes the saved copy match the store: one entry per vault thread, rebuilt when the copy is missing or stale
 * (new messages arrived while the thread was hidden, or the backup came from another phone), entries for
 * threads that are no longer in the vault dropped. `changed` says whether the copy needs writing again.
 */
export async function reconcileVault(
  entries: VaultConversation[],
  ids: number[],
  load: (threadId: number) => Promise<ThreadRow | null>,
  copy: (thread: ThreadRow) => Promise<VaultConversation> = copyConversation,
): Promise<{ entries: VaultConversation[]; changed: boolean }> {
  const byId = new Map(entries.map((entry) => [entry.id, entry]));
  const next: VaultConversation[] = [];
  let changed = false;
  for (const id of ids) {
    const row = await load(id);
    if (!row) { changed = true; continue; }
    const existing = byId.get(id);
    const last = existing?.messages[existing.messages.length - 1];
    if (existing && existing.messages.length === row.messageCount && last?.id === row.latestMessageId) {
      next.push(existing);
    } else {
      next.push(await copy(row));
      changed = true;
    }
  }
  return { entries: next, changed: changed || next.length !== entries.length };
}

/** The unlocked vault: what is saved, brought up to date with the store. */
export async function openVault(platform: VaultPlatform) {
  let saved: VaultConversation[] = [];
  let unreadable = false;
  try {
    saved = await readVault(platform);
  } catch {
    // Written with another key (restored from a backup, or the key was replaced): rebuild from the messages.
    unreadable = true;
  }
  const { entries, changed } = await reconcileVault(saved, await vaultThreadIds(), getThread);
  if (changed || unreadable) await writeVault(platform, entries);
  return entries;
}

export const CLEANUP_WARNING =
  'Moved to the Vault, but old notifications or the home-screen widget may still show these messages. Clear them from the notification shade and remove or re-add the widget.';

/**
 * Save: the encrypted copy first, then the move, so a failed move never leaves a hidden thread without a copy.
 * `onWarning` hears about a move whose old notifications or widget previews could not be cleared.
 */
export async function saveToVault(
  platform: VaultPlatform,
  entries: VaultConversation[],
  threadIds: number[],
  onWarning: (message: string) => void = () => {},
) {
  const rows = (await Promise.all(threadIds.map(getThread))).filter((row): row is ThreadRow => row !== null);
  const added = await Promise.all(rows.map(copyConversation));
  const next = [...entries.filter((entry) => !added.some((replacement) => replacement.id === entry.id)), ...added];
  await writeVault(platform, next);
  const moved = await setThreadsVaulted(added.map((entry) => entry.id), true);
  if (moved.cleanupFailed) onWarning(CLEANUP_WARNING);
  return next;
}

/** Remove: the thread goes back to the inbox first; a stale copy is dropped the next time the vault opens. */
export async function removeFromVault(platform: VaultPlatform, entries: VaultConversation[], threadId: number) {
  await setThreadsVaulted([threadId], false);
  const next = entries.filter((entry) => entry.id !== threadId);
  await writeVault(platform, next).catch(() => {});
  return next;
}

/**
 * After the device key was lost or replaced: native erases the key (after its own confirmation dialog) and the
 * saved copy is deleted here. Native asks for the screen lock first (on a phone with no screen lock: the vault PIN). The messages were never deleted, so every
 * vault conversation goes back to the inbox.
 */
export async function resetVault(platform: VaultPlatform, pin = ''): Promise<boolean> {
  const result = await vaultReset(platform, pin);
  if (!result.ok) {
    // A refusal (PIN needed, wrong PIN, no screen lock) carries a message; a dismissed dialog does not.
    if (result.error) throw new VaultError(result.error, result.errorCode);
    return false;
  }
  localStorage.removeItem(STORAGE_KEY);
  try {
    // Native opened the core's vault session for a minute because the screen lock was just confirmed.
    await setThreadsVaulted(await vaultThreadIds(), false);
  } finally {
    await vaultLock(platform).catch(() => {});
  }
  return true;
}
