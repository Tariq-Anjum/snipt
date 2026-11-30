import { androidCommand } from './messagingPreferences';
import { messagesPage } from './messages';
import type { Capabilities, ThreadRow } from './types';

export interface VaultConversation {
  id: number;
  title: string;
  messages: Array<{ id: number; body: string; outgoing: boolean }>;
}

type VaultPlatform = Capabilities['platform'];
type VaultMode = 'biometric' | 'pin';
const STORAGE_KEY = 'snipt-manual-vault-v1';

interface VaultResult {
  ok: boolean;
  configured?: boolean;
  mode?: VaultMode;
  value?: string;
  error?: string;
}

export function hasVaultEntries() {
  return localStorage.getItem(STORAGE_KEY) !== null;
}

export function configureVault(platform: VaultPlatform, mode: VaultMode, pin = '') {
  return mode === 'pin'
    ? androidCommand<VaultResult>(platform, 'vault_pin', { pin, configure: true })
    : androidCommand<VaultResult>(platform, 'biometric_unlock', { reason: 'Set up your Snipt Vault', configure: true });
}

export async function unlockVault(platform: VaultPlatform, mode: VaultMode, pin: string) {
  const status = await androidCommand<VaultResult>(platform, 'vault_key');
  if (!status.configured && mode === 'pin') throw new Error('Set a PIN in Vault settings first.');
  if (status.mode && status.mode !== mode) throw new Error('Verify your lock type in Vault settings.');
  const result = mode === 'pin'
    ? await androidCommand<VaultResult>(platform, 'vault_pin', { pin, configure: false })
    : await androidCommand<VaultResult>(platform, 'biometric_unlock', { reason: 'Unlock your Snipt Vault', configure: !status.configured });
  if (!result.ok) throw new Error(result.error || 'Vault unlock was cancelled.');
}

export function lockNativeVault(platform: VaultPlatform) {
  return androidCommand<VaultResult>(platform, 'vault_lock');
}

async function crypt(platform: VaultPlatform, value: string, decrypt: boolean) {
  const result = await androidCommand<VaultResult>(platform, 'vault_crypt', { value, decrypt });
  if (!result.ok || typeof result.value !== 'string') throw new Error(result.error || 'The vault is locked.');
  return result.value;
}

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
