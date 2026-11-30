import { call, isTauri } from './core';
import type { Capabilities } from './types';

export const SWIPE_ACTIONS = ['delete', 'reply', 'vault', 'forward', 'none'] as const;
export type SwipeAction = typeof SWIPE_ACTIONS[number];

export const DEFAULT_PREFERENCES = {
  'messaging.notifications': false,
  'messaging.sms.deliveryReports': false,
  'messaging.mms.autoDownload': true,
  'messaging.mms.maxSizeKb': 300,
  'messaging.groupMms': false,
  'messaging.charCounter': true,
  'messaging.signature': '',
  'messaging.sendOnEnter': false,
  'messaging.rcs.companion': true,
  'finance.notifications': true,
  'budget.notifications': true,
  'reminders.payment': true,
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

export function syncNativePreferences(platform: Capabilities['platform'], preferences: MessagingPreferences) {
  const { 'messaging.notifications': messaging, 'messaging.rcs.companion': companion } = preferences;
  return androidCommand<void>(platform, 'set_notification_settings', { settings: {
    'messaging.notifications': messaging,
    'messaging.rcs.companion': companion,
    'finance.notifications': preferences['finance.notifications'],
    'budget.notifications': preferences['budget.notifications'],
    'reminders.payment': preferences['reminders.payment'],
  } });
}
