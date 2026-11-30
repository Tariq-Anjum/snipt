import { useEffect, useState } from 'react';
import { Bell, Check, Clock, ExternalLink, X } from 'lucide-react';
import type { ReminderItem } from '../api';

const SNOOZE_KEY = 'snipt-reminder-snooze-v1';
const ONE_HOUR = 60 * 60_000;

export function PinnedReminders({ reminders, enabled, nowMs, onDone, onOpen, onAll }: {
  reminders: ReminderItem[];
  enabled: boolean;
  nowMs: number;
  onDone: (smsId: number) => void;
  onOpen: (threadId: number) => void;
  onAll: () => void;
}) {
  const [hidden, setHidden] = useState<Record<number, number | null>>(() => {
    try { return JSON.parse(localStorage.getItem(SNOOZE_KEY) ?? '{}') ?? {}; }
    catch { return {}; }
  });
  useEffect(() => {
    try { localStorage.setItem(SNOOZE_KEY, JSON.stringify(hidden)); } catch { /* Keep this session's choices. */ }
  }, [hidden]);

  const pending = reminders.filter((r) =>
    !r.isDone && (enabled || r.reminder.kind !== 'BillDue') && (hidden[r.smsId] ?? nowMs) <= nowMs && hidden[r.smsId] !== null
  );
  if (!pending.length) return null;
  const item = pending[0];
  const link = reminderSite(item.body);
  return (
    <section aria-label="Pinned reminders" className="mx-3 mb-2 max-h-[27vh] overflow-y-auto rounded-2xl bg-amber-100/85 text-amber-950 dark:bg-amber-950/70 dark:text-amber-100 px-3 py-2">
      <div className="flex items-start gap-2">
        <Bell size={15} className="mt-0.5 shrink-0" aria-hidden="true" />
        <div className="min-w-0 flex-1">
          <p className="text-sm font-semibold break-words">{item.reminder.summary || item.sender}</p>
          {item.reminder.dateText && <p className="text-xs">{item.reminder.dateText}</p>}
        </div>
        <button type="button" aria-label="Dismiss reminder" title="Dismiss reminder" onClick={() => setHidden({ ...hidden, [item.smsId]: null })}><X size={17} /></button>
      </div>
      <div className="flex flex-wrap items-center gap-x-3 mt-1 text-xs font-semibold">
        <button type="button" className="inline-flex items-center gap-1 min-h-8" onClick={() => onDone(item.smsId)}>
          <Check size={15} />{item.reminder.kind === 'BillDue' ? 'Mark paid' : 'Done'}
        </button>
        <button type="button" className="inline-flex items-center gap-1 min-h-8" onClick={() => setHidden({ ...hidden, [item.smsId]: Date.now() + ONE_HOUR })}>
          <Clock size={14} />Snooze 1h
        </button>
        {link ? <a href={link.href} target="_blank" rel="noreferrer" className="inline-flex items-center gap-1 min-h-8 break-all"><ExternalLink size={14} />{link.hostname}</a> :
          <button type="button" onClick={() => onOpen(item.threadId)} className="min-h-8">Open message</button>}
        {pending.length > 1 && <button type="button" className="min-h-8" onClick={onAll}>{pending.length - 1} more</button>}
      </div>
    </section>
  );
}

function reminderSite(body: string) {
  const match = body.match(/https:\/\/[^\s<>"']+/i)?.[0]?.replace(/[).,;]+$/, '');
  if (!match) return null;
  try {
    const url = new URL(match);
    return url.protocol === 'https:' && !url.username && !url.password ? url : null;
  } catch {
    return null;
  }
}
