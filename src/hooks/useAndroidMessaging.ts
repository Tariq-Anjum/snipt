import { useCallback, useEffect, useRef, useState } from 'react';
import { androidCommand, type AndroidStatus, type Permission, type PhoneContact } from '../api/messagingPreferences';
import type { Capabilities } from '../api';
import { normalizePhone, type SavedContact } from '../engine/contacts';

type Platform = Capabilities['platform'];
type CompanionEvent = { threadId: number; conversationKey: string };

async function loadPhoneContacts(platform: Platform, status: AndroidStatus) {
  if (!status.contactsGranted) return [];
  const { contacts } = await androidCommand<{ contacts: PhoneContact[] }>(platform, 'list_contacts');
  return contacts.flatMap(({ name, numbers, starred }) =>
    numbers.map((phone) => ({ id: `phone:${phone}`, name, phone, normalizedPhone: normalizePhone(phone), label: starred ? 'Starred' : undefined }))
  );
}

function listenForMessagingChanges(refresh: () => void, received: (event: CompanionEvent) => void) {
  let live = true;
  const off: Array<() => void> = [];
  const keep = (unsubscribe: () => void) => live ? off.push(unsubscribe) : unsubscribe();
  void import('@tauri-apps/api/event').then(({ listen }) => Promise.all([
    listen<CompanionEvent>('companion-message', ({ payload }) => received(payload)).then(keep),
    listen('default-role-changed', refresh).then(keep),
  ])).catch(() => {});
  document.addEventListener('visibilitychange', refresh);
  return () => {
    live = false;
    off.forEach((unsubscribe) => unsubscribe());
    document.removeEventListener('visibilitychange', refresh);
  };
}

export function useAndroidMessaging(platform: Platform, refreshCaps: () => void, onChanged: () => void) {
  const [status, setStatus] = useState<AndroidStatus>();
  const [phoneContacts, setPhoneContacts] = useState<SavedContact[]>([]);
  const replyKeys = useRef(new Map<number, string>());
  const request = useRef(0);

  const refreshStatus = useCallback(async (provided?: AndroidStatus) => {
    const current = ++request.current;
    try {
      const next = provided ?? await androidCommand<AndroidStatus>(platform, 'status');
      if (current !== request.current) return;
      setStatus(next);
      const contacts = await loadPhoneContacts(platform, next);
      if (current === request.current) setPhoneContacts(contacts);
    } catch {
      if (current === request.current) setPhoneContacts([]);
    }
  }, [platform]);

  useEffect(() => {
    if (platform !== 'android') return;
    void refreshStatus();
    const unlisten = listenForMessagingChanges(() => {
      if (document.hidden) return;
      refreshCaps();
      void refreshStatus();
    }, ({ threadId, conversationKey }) => {
      if (threadId && conversationKey) replyKeys.current.set(threadId, conversationKey);
      onChanged();
    });
    return () => { request.current += 1; unlisten(); };
  }, [platform, refreshStatus, refreshCaps, onChanged]);

  async function grant(set: Permission[]) {
    const next = await androidCommand<AndroidStatus>(platform, 'request_permissions', { set });
    await refreshStatus(next);
    refreshCaps();
    onChanged();
  }

  return { status, phoneContacts, grant, replyKey: (threadId: number) => replyKeys.current.get(threadId) };
}
