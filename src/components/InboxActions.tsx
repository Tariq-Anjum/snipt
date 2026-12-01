import { CheckSquare, Forward, LockKeyhole, Reply, Trash2, X } from 'lucide-react';
import type { SwipeAction } from '../api/messagingPreferences';
import type { Capabilities } from '../api/types';

export const COMPANION_DELETE_LINE = 'Your main texting app still has its copy.';

export function isAndroidCompanion(platform: Capabilities['platform'], defaultSmsRole: boolean): boolean {
  return platform === 'android' && !defaultSmsRole;
}

export function companionDeleteNotice(base: string, platform: Capabilities['platform'], defaultSmsRole: boolean): string {
  return isAndroidCompanion(platform, defaultSmsRole) ? `${base}\n${COMPANION_DELETE_LINE}` : base;
}

export function InboxDeleteBanner({ count, companionAndroid, onUndo }: {
  count: number;
  companionAndroid: boolean;
  onUndo: () => void;
}) {
  return (
    <div role="status" className="pointer-events-auto w-full rounded-xl bg-slate-900 text-white flex items-center justify-between gap-3 px-4 py-2 text-sm shadow-xl">
      <div>
        <span>Deleting {count} {count === 1 ? 'conversation' : 'conversations'}</span>
        {companionAndroid && <p className="text-xs text-slate-300">{COMPANION_DELETE_LINE}</p>}
      </div>
      <button type="button" onClick={onUndo} className="p-2 font-bold text-sky-200 shrink-0">Undo</button>
    </div>
  );
}

export function FloatingStatusStack({ deleteCount, companionAndroid, onUndo, notice }: {
  deleteCount: number;
  companionAndroid: boolean;
  onUndo: () => void;
  notice: string | null;
}) {
  if (!notice && deleteCount <= 0) return null;
  return (
    <div className="pointer-events-none fixed bottom-[calc(var(--inset-bottom,0px)+5rem)] md:bottom-6 inset-x-4 md:left-auto md:right-6 mx-auto md:mx-0 max-w-md md:w-96 z-50 flex flex-col gap-2">
      {notice && (
        <div
          role="status"
          className="pointer-events-auto px-4 py-3 text-xs font-medium whitespace-pre-line rounded-xl border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 text-slate-800 dark:text-slate-100 shadow-lg"
        >
          {notice}
        </div>
      )}
      {deleteCount > 0 && (
        <InboxDeleteBanner
          count={deleteCount}
          companionAndroid={companionAndroid}
          onUndo={onUndo}
        />
      )}
    </div>
  );
}

export const INBOX_ACTIONS = [
  { id: 'reply', label: 'Reply', icon: Reply },
  { id: 'forward', label: 'Forward', icon: Forward },
  { id: 'delete', label: 'Delete', icon: Trash2 },
  { id: 'vault', label: 'Save to Vault', icon: LockKeyhole },
] as const;

export function InboxSelectionBar({ count, all, onToggleAll, close, disabled, action }: {
  count: number;
  all: boolean;
  onToggleAll: () => void;
  close: () => void;
  disabled: (action: SwipeAction) => boolean;
  action: (action: SwipeAction) => void;
}) {
  return (
    <div className="selection-enter absolute inset-0 flex items-center gap-2 px-3 bg-white dark:bg-slate-900 glass-chrome text-slate-900 dark:text-white">
      <button type="button" aria-label="Close selection" onClick={close} className="p-2"><X size={19} /></button>
      <label className="flex items-center gap-2 min-h-10 shrink-0 text-xs font-semibold">
        <input type="checkbox" aria-label="Select all in current tab" checked={all} onChange={onToggleAll} />
        <span>{count} selected</span>
      </label>
      <div className="ml-auto flex items-center gap-0.5">
        {INBOX_ACTIONS.map(({ id, label, icon: Icon }) => (
          <button key={id} type="button" aria-label={label} title={label} disabled={disabled(id)} onClick={() => action(id)}
            className="p-2 rounded-lg hover:bg-slate-100 dark:hover:bg-slate-800 disabled:opacity-35">
            <Icon size={18} />
          </button>
        ))}
      </div>
    </div>
  );
}

export function InboxActionMenu({ name, select, selectAll, close, action, disabled }: {
  name: string;
  select: () => void;
  selectAll: () => void;
  close: () => void;
  action: (action: SwipeAction) => void;
  disabled: (action: SwipeAction) => boolean;
}) {
  return (
    <div className="fixed inset-0 z-50 flex items-end sm:items-center justify-center">
      <button type="button" onClick={close} aria-label="Close conversation actions" className="absolute inset-0 bg-black/45" />
      <div role="dialog" aria-modal="true" aria-label="Conversation actions" className="sheet-enter relative w-full sm:max-w-sm rounded-t-3xl sm:rounded-3xl bg-white dark:bg-slate-900 glass-sheet p-4 safe-bottom">
        <p className="p-2 font-semibold truncate">{name}</p>
        {INBOX_ACTIONS.map(({ id, label, icon: Icon }) => (
          <button key={id} type="button" disabled={disabled(id)} onClick={() => action(id)}
            className="flex w-full items-center gap-3 rounded-lg p-2.5 text-sm hover:bg-slate-100 dark:hover:bg-slate-800 disabled:opacity-40">
            <Icon size={17} />{label}
          </button>
        ))}
        <button type="button" onClick={select} className="flex w-full items-center gap-3 rounded-lg p-2.5 text-sm"><CheckSquare size={17} />Select</button>
        <button type="button" onClick={selectAll} className="flex w-full items-center gap-3 rounded-lg p-2.5 text-sm"><CheckSquare size={17} />Select all in current tab</button>
      </div>
    </div>
  );
}
