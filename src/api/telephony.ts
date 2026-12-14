import { call, isTauri } from './core';
import type {
  Capabilities, CompanionMessageEvent, NativeMessagingPrefs, NativeNotificationSettings, NativeVaultResult, PhoneContact,
  PhonePermission, TelephonyStatus,
} from './types';
import type { WidgetSnapshot } from './widgetSnapshot';

export type { WidgetSnapshot };

// Android shell (tauri-plugin-telephony). Every helper is a no-op / null off
// Android, so callers do not branch on platform themselves.

const onAndroid = (p: Capabilities['platform']) => p === 'android' && isTauri();

/** Opens the system "set default SMS app" dialog; resolves to the new state. */
export async function requestDefaultSmsRole(
  platform: Capabilities['platform']
): Promise<boolean> {
  if (!onAndroid(platform)) return false;
  const r = await call<{ held: boolean }>('plugin:telephony|request_default_sms_role');
  return r.held;
}

export type CopyResult = 'ok' | 'failed' | 'unsupported';

/**
 * Copies a one-time code with EXTRA_IS_SENSITIVE and a native 30 s wipe that
 * clears only this copy's clip (ownership token; best-effort when Android
 * hides the clipboard). `ok` only after the clip was really set; `failed`
 * means nothing was copied; `unsupported` off Android (web clipboard path).
 */
export async function copySensitive(
  platform: Capabilities['platform'],
  text: string
): Promise<CopyResult> {
  // Platform not known yet: never fall back to the web clipboard (R4 #6).
  if (platform === 'pending' || (platform === 'android' && !isTauri())) return 'failed';
  if (!onAndroid(platform)) return 'unsupported';
  try {
    await call('plugin:telephony|copy_sensitive', { text, clearAfterMs: 30_000 });
    return 'ok';
  } catch {
    return 'failed';
  }
}

/**
 * FLAG_SECURE: `vault` while a sensitive screen shows; `global` = user pref.
 * Resolves to the window's actual secure state read back on the UI thread
 * (false on failure). Off Android there is no such flag: resolves `false`.
 */
export async function setSecure(
  platform: Capabilities['platform'],
  scope: 'vault' | 'global',
  on: boolean
): Promise<boolean> {
  if (!onAndroid(platform)) return false;
  try {
    const r = await call<{ ok: boolean }>('plugin:telephony|set_secure', { scope, on });
    return r.ok === true;
  } catch {
    return false;
  }
}

let vaultHolders = 0;

/**
 * Holds the `vault` FLAG_SECURE scope for a reveal control. Resolves to a
 * release function once the native flag is confirmed on (Android), or null
 * when it could not be confirmed: the caller must keep the code hidden then.
 * Fails closed (R4 #6): while the platform is still `pending` (or Android
 * outside the native runtime) it resolves null. Only a confirmed Linux
 * desktop / dev browser (no capture protection exists) resolves at once.
 * Reference-counted across the vault tab and thread reveals.
 */
export async function acquireVaultSecure(
  platform: Capabilities['platform']
): Promise<(() => void) | null> {
  if (platform === 'linux' || platform === 'web') return () => {};
  if (!onAndroid(platform)) return null;
  vaultHolders += 1;
  let released = false;
  const release = () => {
    if (released) return;
    released = true;
    vaultHolders = Math.max(0, vaultHolders - 1);
    if (vaultHolders === 0) void setSecure(platform, 'vault', false);
  };
  const ok = await setSecure(platform, 'vault', true);
  if (!ok) {
    release();
    return null;
  }
  return release;
}

/**
 * Explicit "import missing messages" (Android): re-imports phone inbox rows
 * Snipt never stored and did not delete itself. Resolves to the number
 * imported; rejects when SMS access is missing.
 */
export async function importMissing(platform: Capabilities['platform']): Promise<number> {
  if (!onAndroid(platform)) return 0;
  const r = await call<{ imported: number }>('plugin:telephony|import_inbox');
  return r.imported;
}

export interface ComposeDraft {
  address: string;
  body: string;
}

export interface ComposeHandoff {
  draft: ComposeDraft | null;
  /** Tab a home-screen widget tap asked for. */
  tab: 'inbox' | 'finance' | 'budget' | 'compose' | 'settings' | null;
  /** Thread a home-screen widget row asked to open. */
  threadId: number | null;
}

/** Draft handed over by another app (SENDTO sms:/smsto:, SEND text), or a widget tab/thread. */
export async function takeComposeDraft(
  platform: Capabilities['platform']
): Promise<ComposeHandoff> {
  const none: ComposeHandoff = { draft: null, tab: null, threadId: null };
  if (!onAndroid(platform)) return none;
  try {
    const d = await call<{ present: boolean; address: string; body: string; tab?: string; threadId?: number }>(
      'plugin:telephony|take_compose'
    );
    const tab =
      d.tab === 'inbox' || d.tab === 'finance' || d.tab === 'budget' || d.tab === 'compose' || d.tab === 'settings'
        ? d.tab
        : null;
    const threadId =
      typeof d.threadId === 'number' && Number.isFinite(d.threadId) && d.threadId > 0 ? d.threadId : null;
    return {
      draft: d.present ? { address: d.address, body: d.body } : null,
      tab,
      threadId,
    };
  } catch {
    return none;
  }
}

/**
 * Native events: `sms-received`, `sms-changed`, `send-status` (store changed
 * by a receiver/notification action) and `compose` (a draft is waiting).
 */
export function onNativeEvents(handlers: {
  'sms-received'?: () => void;
  'sms-changed'?: () => void;
  'send-status'?: () => void;
  compose?: () => void;
  'default-role-changed'?: (payload: { held: boolean }) => void;
  'companion-message'?: (payload: CompanionMessageEvent) => void;
  'vault-locked'?: () => void;
}): () => void {
  if (!isTauri()) return () => {};
  const offs: Array<() => void> = [];
  let closed = false;
  import('@tauri-apps/api/event')
    .then(({ listen }) =>
      Promise.all(
        Object.entries(handlers).map(([name, fn]) =>
          listen(name, ({ payload }) => (fn as (event: unknown) => void)?.(payload))
            .then((u) => (closed ? u() : offs.push(u)))
        )
      )
    )
    .catch(() => {});
  return () => {
    closed = true;
    offs.forEach((u) => u());
  };
}

/** Status/navigation bar icons: `light` = light app background, dark icons. */
export async function setSystemBars(
  platform: Capabilities['platform'],
  light: boolean
): Promise<void> {
  if (!onAndroid(platform)) return;
  try {
    await call('plugin:telephony|set_system_bars', { light });
  } catch {
    // older shell without the command: icons keep the system default
  }
}

/** Home-screen widget snapshot is defined in `./widgetSnapshot` (`WidgetSnapshot`). */
export async function updateWidgets(
  platform: Capabilities['platform'],
  snapshot: WidgetSnapshot,
  epoch?: number
): Promise<boolean> {
  if (!onAndroid(platform)) return false;
  try {
    const r = await call<{ ok: boolean }>('plugin:telephony|update_widgets', {
      snapshot: JSON.stringify(snapshot),
      ...(epoch !== undefined ? { epoch } : {}),
    });
    return r.ok === true;
  } catch {
    return false;
  }
}

export async function getWidgetEpoch(platform: Capabilities['platform']): Promise<number> {
  if (!onAndroid(platform)) return 0;
  try {
    const r = await call<{ epoch: number }>('plugin:telephony|widget_epoch');
    return typeof r.epoch === 'number' && Number.isFinite(r.epoch) ? r.epoch : 0;
  } catch {
    return 0;
  }
}

export async function syncWidgetContacts(
  platform: Capabilities['platform'],
  contacts: Record<string, string>
): Promise<boolean> {
  if (!onAndroid(platform)) return false;
  try {
    const r = await call<{ ok: boolean }>('plugin:telephony|sync_widget_contacts', { contacts });
    return r.ok === true;
  } catch {
    return false;
  }
}

export function telephonyStatus(platform: Capabilities['platform']): Promise<TelephonyStatus | null> {
  return onAndroid(platform) ? call('plugin:telephony|status') : Promise.resolve(null);
}

export function requestPermissions(platform: Capabilities['platform'], set: PhonePermission[]): Promise<TelephonyStatus | null> {
  return onAndroid(platform) ? call('plugin:telephony|request_permissions', { set }) : Promise.resolve(null);
}

export function listContacts(platform: Capabilities['platform']): Promise<{ contacts: PhoneContact[] }> {
  return onAndroid(platform) ? call('plugin:telephony|list_contacts') : Promise.resolve({ contacts: [] });
}

export function companionReply(
  platform: Capabilities['platform'],
  args: { conversationKey: string; address: string; body: string },
): Promise<{ sent: boolean; reason?: string }> {
  return onAndroid(platform) ? call('plugin:telephony|companion_reply', args) :
    Promise.resolve({ sent: false, reason: 'Companion replies require Android' });
}

export async function openDefaultSmsAppSettings(platform: Capabilities['platform']): Promise<void> {
  if (onAndroid(platform)) await call('plugin:telephony|open_default_sms_app_settings');
}

export async function openSmsConversation(platform: Capabilities['platform'], address: string): Promise<void> {
  if (onAndroid(platform)) await call('plugin:telephony|open_sms_conversation', { address });
}

export async function openNotificationListenerSettings(platform: Capabilities['platform']): Promise<void> {
  if (onAndroid(platform)) await call('plugin:telephony|open_notification_listener_settings');
}

export async function openAppNotificationSettings(platform: Capabilities['platform'], packageName: string): Promise<void> {
  if (onAndroid(platform)) await call('plugin:telephony|open_app_notification_settings', { package: packageName });
}

/** Snipt's newest GitHub release (Android); `version` is set only when it is newer. Throws with a readable message. */
export type UpdateCheck = { current: string; version?: string; notes: string; size: number };
export const checkUpdate = (): Promise<UpdateCheck> => call<UpdateCheck>('plugin:telephony|check_update');
/** Downloads and checks the offered version; Android then asks to install. `false`: Android's "install unknown apps" screen opened first. */
export const installUpdate = async (): Promise<boolean> => (await call<{ ok: boolean }>('plugin:telephony|install_update')).ok;
/** Linux: quits and starts the updated Snipt. */
export const relaunchApp = (): Promise<unknown> => call('plugin:telephony|relaunch');

/** Opens an https link in the phone's browser (native intent). Throws when it cannot. */
export async function openUrl(platform: Capabilities['platform'], url: string): Promise<void> {
  if (!onAndroid(platform)) throw new Error('Opening links requires the Android app.');
  await call('plugin:telephony|open_url', { url });
}

export async function setNotificationSettings(
  platform: Capabilities['platform'],
  settings: NativeNotificationSettings,
): Promise<void> {
  if (onAndroid(platform)) await call('plugin:telephony|set_notification_settings', { settings });
}

export async function setMessagingPrefs(platform: Capabilities['platform'], settings: NativeMessagingPrefs): Promise<void> {
  if (onAndroid(platform)) await call('plugin:telephony|set_messaging_prefs', { settings });
}

function vaultCommand(
  platform: Capabilities['platform'],
  command: string,
  args?: Record<string, unknown>,
): Promise<NativeVaultResult> {
  return onAndroid(platform) ? call(`plugin:telephony|${command}`, args) :
    Promise.resolve({ ok: false, error: 'Device vault requires Android' });
}

export const biometricUnlock = (p: Capabilities['platform'], reason: string, configure = false, attemptId?: number) =>
  vaultCommand(p, 'biometric_unlock', attemptId === undefined ? { reason, configure } : { reason, configure, attemptId });
/** Checks the availability of the native key; key bytes stay in Android. */
export const vaultKey = (p: Capabilities['platform']) => vaultCommand(p, 'vault_key');
export const vaultPin = (p: Capabilities['platform'], pin: string, configure = false, attemptId?: number) =>
  vaultCommand(p, 'vault_pin', attemptId === undefined ? { pin, configure } : { pin, configure, attemptId });
export const vaultLock = (p: Capabilities['platform']) => vaultCommand(p, 'vault_lock');
export const vaultRestoreBegin = (p: Capabilities['platform']): Promise<{ attemptId: number }> =>
  onAndroid(p) ? call<{ attemptId: number }>('plugin:telephony|vault_restore_begin') : Promise.resolve({ attemptId: 0 });
export const vaultRestoreAbort = (p: Capabilities['platform'], attemptId?: number): Promise<NativeVaultResult> =>
  onAndroid(p)
    ? call<NativeVaultResult>('plugin:telephony|vault_restore_abort', attemptId === undefined ? {} : { attemptId })
    : Promise.resolve({ ok: false, error: 'Device vault requires Android' });
/**
 * Erases the device vault key after an explicit native confirmation dialog. On a phone with no screen lock the
 * vault PIN is required (`vault_pin_required` asks for it, `vault_lock_required` when no PIN exists either).
 * On `{ok: true}` the caller must also delete the vault items it stored (they can no longer be decrypted).
 */
export const vaultReset = (p: Capabilities['platform'], pin = '') => vaultCommand(p, 'vault_reset', { pin });
