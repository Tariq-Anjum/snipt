import { useEffect, useState } from 'react';
import { loadPreferences, syncNativePreferences, type SetPreference } from '../api/messagingPreferences';
import type { Capabilities } from '../api';

const ROLE_KEY = 'snipt.lastDefaultSmsRole';

export function useMessagingPreferences(platform: Capabilities['platform'], held: boolean, theme: string, mode: string) {
  const [saved, setSaved] = useState(loadPreferences);
  const [previousRole, setPreviousRole] = useState(() => localStorage.getItem(ROLE_KEY));
  // null until the Android app answered; false when this build has no command to apply the SMS/MMS settings.
  const [nativePrefsSupported, setNativePrefsSupported] = useState<boolean | null>(null);
  const roleChanged = previousRole !== String(held);
  // Messaging alerts follow the default-SMS role (ON when Snipt holds it, OFF when not); the owner can change
  // the switch afterwards in either state.
  const notifications = platform === 'android' && roleChanged ? held : saved['messaging.notifications'];
  const preferences = { ...saved, 'messaging.notifications': notifications };
  const setPreference: SetPreference = (key, value) => {
    localStorage.setItem(key, JSON.stringify(value));
    setSaved((previous) => ({ ...previous, [key]: value }));
  };

  useEffect(() => {
    if (platform !== 'android' || !roleChanged) return;
    localStorage.setItem(ROLE_KEY, String(held));
    setPreference('messaging.notifications', held);
    setPreviousRole(String(held));
  }, [platform, held, roleChanged]);

  useEffect(() => {
    localStorage.setItem('ui.theme', JSON.stringify(theme));
    localStorage.setItem('ui.mode', JSON.stringify(mode));
  }, [theme, mode]);

  useEffect(() => {
    if (platform !== 'android') return;
    let live = true;
    void syncNativePreferences(platform, { ...saved, 'messaging.notifications': notifications })
      .then((supported) => { if (live) setNativePrefsSupported(supported); })
      .catch(() => {});
    return () => { live = false; };
  }, [platform, saved, notifications]);

  return { preferences, setPreference, nativePrefsSupported };
}
