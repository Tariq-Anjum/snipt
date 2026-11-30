import { call, isTauri } from './core';
import { setMessagingPrefs, setNotificationSettings } from './telephony';
import type { Capabilities } from './types';

export const SWIPE_ACTIONS = ['delete', 'reply', 'vault', 'forward', 'none'] as const;
export type SwipeAction = typeof SWIPE_ACTIONS[number];

/**
 * The SMS/MMS defaults equal what the Android side did before these settings existed (delivery reports on, MMS up to
 * 8 MB, group MMS on, automatic download), so the first sync never changes behaviour. The native defaults are in
 * NotificationPrefs.kt (`enabled`, `mmsLimitBytes`); messagingPreferences.test.ts keeps the two together.
 */
export const DEFAULT_PREFERENCES = {
  'messaging.notifications': false,
  'messaging.sms.deliveryReports': true,
  'messaging.mms.autoDownload': true,
  'messaging.mms.maxSizeKb': 8192,
  'messaging.groupMms': true,
  'messaging.charCounter': true,
  'messaging.signature': '',
  'messaging.sendOnEnter': true,
  'messaging.rcs.companion': true,
  'finance.notifications': true,
  'budget.notifications': true,
  'reminders.payment': true,
  /** Show bill reminder cards above the first conversation; separate from the reminder notifications. */
  'reminders.showCards': true,
  'inbox.searchPosition': 'bottom' as 'top' | 'bottom',
  'inbox.swipeLeftToRight': 'delete' as SwipeAction,
  'inbox.swipeRightToLeft': 'reply' as SwipeAction,
  'vault.lock': 'biometric' as 'biometric' | 'pin',
};

export type MessagingPreferences = typeof DEFAULT_PREFERENCES;
export type SetPreference = <K extends keyof MessagingPreferences>(key: K, value: MessagingPreferences[K]) => void;

export const loadPreferences = (): MessagingPreferences => Object.fromEntries(
  Object.entries(DEFAULT_PREFERENCES).map(([key, fallback]) => {
    try {
      const raw = localStorage.getItem(key);
      const value: unknown = raw === null ? fallback : JSON.parse(raw);
      return [key, typeof value === typeof fallback ? value : fallback];
    } catch {
      return [key, fallback];
    }
  })
) as MessagingPreferences;

export type Permission = 'sms' | 'contacts' | 'phone' | 'notifications';

export interface AndroidStatus {
  defaultSmsRole: boolean;
  canSend: boolean;
  smsGranted?: boolean;
  contactsGranted?: boolean;
  notificationListenerEnabled?: boolean;
  phoneGranted?: boolean;
  notificationsGranted?: boolean;
  notifications?: boolean;
}

export interface PhoneContact {
  name: string;
  numbers: string[];
  starred: boolean;
}

// Compatibility bridge until the native slice's typed wrappers are available.
export function androidCommand<T>(platform: Capabilities['platform'], command: string, args?: Record<string, unknown>): Promise<T> {
  if (platform !== 'android' || !isTauri()) return Promise.reject(new Error('Requires the Android app.'));
  return call<T>(`plugin:telephony|${command}`, args);
}

/**
 * Sends the preferences the Android side reads (notification switches plus the SMS/MMS settings). Resolves true when
 * `set_messaging_prefs` took them, false when this build only has the older notification command (then the SMS/MMS
 * settings cannot take effect and the UI says so).
 */
export async function syncNativePreferences(platform: Capabilities['platform'], preferences: MessagingPreferences): Promise<boolean> {
  const notifications = {
    'messaging.notifications': preferences['messaging.notifications'],
    'messaging.rcs.companion': preferences['messaging.rcs.companion'],
    'finance.notifications': preferences['finance.notifications'],
    'budget.notifications': preferences['budget.notifications'],
    'reminders.payment': preferences['reminders.payment'],
  };
  try {
    await setMessagingPrefs(platform, {
      ...notifications,
      'messaging.sms.deliveryReports': preferences['messaging.sms.deliveryReports'],
      'messaging.mms.autoDownload': preferences['messaging.mms.autoDownload'],
      'messaging.mms.maxSizeKb': preferences['messaging.mms.maxSizeKb'],
      'messaging.groupMms': preferences['messaging.groupMms'],
    });
    return true;
  } catch {
    await setNotificationSettings(platform, notifications);
    return false;
  }
}
