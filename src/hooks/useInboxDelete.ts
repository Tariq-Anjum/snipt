import { useEffect, useState } from 'react';
import { deleteMessages, messagesPage, type ThreadRow } from '../api';

async function snapshotIds(thread: ThreadRow) {
  const ids: number[] = [];
  let cursor = { tsMs: thread.latestTs, id: thread.latestMessageId };
  ids.push(cursor.id);
  for (;;) {
    const page = await messagesPage(thread.threadId, cursor, 100);
    ids.push(...page.messages.map(({ sms }) => sms.id));
    if (!page.next) return ids;
    cursor = page.next;
  }
}

export function useInboxDelete(onChanged: () => void, onError: (error: string) => void) {
  const [pending, setPending] = useState<{ rows: ThreadRow[]; expires: number } | null>(null);
  useEffect(() => {
    if (!pending) return;
    const timer = setTimeout(() => {
      setPending(null);
      void Promise.all(pending.rows.map(snapshotIds))
        .then((sets) => deleteMessages(sets.flat()))
        .then(({ failedIds }) => {
          if (failedIds.length) onError('Some messages could not be deleted from the system SMS store.');
        })
        .catch(() => onError('Snipt could not confirm that the conversations were deleted.'))
        .finally(onChanged);
    }, Math.max(0, pending.expires - Date.now()));
    return () => clearTimeout(timer);
  }, [pending, onChanged, onError]);

  const queue = (rows: ThreadRow[]) => setPending((previous) => ({
    rows: [...new Map([...(previous?.rows ?? []), ...rows].map((row) => [row.threadId, row])).values()],
    expires: Date.now() + 6000,
  }));
  return { pending: pending?.rows ?? [], queue, undo: () => setPending(null) };
}
