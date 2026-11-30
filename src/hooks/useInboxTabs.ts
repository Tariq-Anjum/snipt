import { useEffect, useMemo, useState } from 'react';
import { inboxCounts, type InboxCounts, type SimFilter } from '../api';
import type { InboxTabCounts } from '../api/inboxTabs';

/** Per-tab counts and the newest OTP time from the engine (store column `inbox_tab`). */
export function useInboxTabs(sim: SimFilter, version: number, enabled = true) {
  const [source, setSource] = useState<{ sim: SimFilter; counts: InboxCounts }>();
  useEffect(() => {
    if (!enabled) return;
    let live = true;
    void inboxCounts(sim).then((counts) => {
      if (live) setSource({ sim, counts });
    }).catch(() => {
      if (live) setSource(undefined);
    });
    return () => { live = false; };
  }, [sim, version, enabled]);

  const counts = useMemo<InboxTabCounts | null>(() =>
    source?.sim === sim ? { ...source.counts, newestOtpMs: source.counts.latestOtpTs ?? 0 } : null, [source, sim]);
  return { counts };
}
