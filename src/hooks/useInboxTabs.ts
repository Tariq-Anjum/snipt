import { useEffect, useMemo, useState } from 'react';
import { inboxCounts, otpItems, type SimFilter } from '../api';
import { collectThreads, rowInboxTab, type InboxTabCounts } from '../api/inboxTabs';
import { normalizePhone, type SavedContact } from '../engine/contacts';

async function loadTabs(sim: SimFilter) {
  const counts: InboxTabCounts = await inboxCounts(sim);
  const [all, spam, codes] = await Promise.all([
    counts.tabs ? [] : collectThreads('All', sim),
    counts.tabs ? [] : collectThreads('Spam', sim),
    counts.latestOtpTs === undefined ? otpItems().catch(() => []) : [],
  ]);
  const rows = [...new Map([...all, ...spam].map((row) => [row.threadId, row])).values()];
  const latestRowOtp = rows.reduce((latest, row) => row.latestHasOtp ? Math.max(latest, row.latestTs) : latest, 0);
  const legacyOtp = codes.reduce((latest, { item }) =>
    (sim === 'all' || item.simSlot === sim) ? Math.max(latest, item.timestampMs) : latest, latestRowOtp);
  const newestOtpMs = counts.latestOtpTs === undefined ? legacyOtp : counts.latestOtpTs ?? 0;
  return { sim, counts, rows, newestOtpMs };
}

export function useInboxTabs(sim: SimFilter, version: number, contacts: SavedContact[], enabled = true) {
  const [source, setSource] = useState<Awaited<ReturnType<typeof loadTabs>>>();
  useEffect(() => {
    if (!enabled) return;
    let live = true;
    void loadTabs(sim).then((data) => {
      if (live) setSource(data);
    }).catch(() => {
      if (live) setSource(undefined);
    });
    return () => { live = false; };
  }, [sim, version, enabled]);

  const counts = useMemo(() => {
    if (!source || source.sim !== sim) return null;
    if (source.counts.tabs) return { ...source.counts, newestOtpMs: source.newestOtpMs };
    const saved = new Set(contacts.map((contact) => contact.normalizedPhone));
    const tabs = { All: source.rows.length } as NonNullable<InboxTabCounts['tabs']>;
    for (const row of source.rows) {
      const tab = rowInboxTab(row, saved.has(normalizePhone(row.sender)));
      tabs[tab] = (tabs[tab] ?? 0) + 1;
    }
    return { ...source.counts, tabs, newestOtpMs: source.newestOtpMs };
  }, [source, sim, contacts]);

  return { counts, legacyRows: source?.sim === sim && !source.counts.tabs ? source.rows : null };
}
