import { useEffect, useState } from 'react';
import { loadPreferences, syncNativePreferences, type SetPreference } from '../api/messagingPreferences';
import type { Capabilities } from '../api';

const ROLE_KEY = 'snipt.lastDefaultSmsRole';

export function useMessagingPreferences(platform: Capabilities['platform'], held: boolean, theme: string, mode: string) {
  const [saved, setSaved] = useState(loadPreferences);
  const [previousRole, setPreviousRole] = useState(() => localStorage.getItem(ROLE_KEY));
  const roleChanged = previousRole !== String(held);
  const notifications = held && (roleChanged || saved['messaging.notifications']);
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
    void syncNativePreferences(platform, { ...saved, 'messaging.notifications': notifications }).catch(() => {
      // Older Android builds have no notification settings command.
    });
  }, [platform, saved, notifications]);

  return { preferences, setPreference };
}
