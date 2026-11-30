import { useVirtualizer } from '@tanstack/react-virtual';
import {
  Database,
  PenSquare,
  Search,
  Ellipsis,
  Sparkles,
  X,
} from 'lucide-react';
import { memo, useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import type { OperatingMode } from './SettingsSheet';
import { ThreadPane } from './ThreadPane';
import type {
  Capabilities,
  Category,
  InboxFilter,
  SimFilter,
  ThreadRow,
} from '../api';
import {
  looksLikePhoneNumber,
  normalizePhone,
  resolveContactName,
  type SavedContact,
} from '../engine/contacts';
import { useThreadList, useTranslation } from '../hooks/data';
import { collectThreads, INBOX_TABS, rowInboxTab, type InboxTab, type InboxTabCounts, type InboxViewFilter } from '../api/inboxTabs';
import { type MessagingPreferences, type SwipeAction } from '../api/messagingPreferences';
import { useInboxGesture } from '../hooks/useInboxGesture';
import { useBackLayer } from '../utils/backStack';
import { InboxActionMenu, INBOX_ACTIONS } from './InboxActions';
import { formatMoney, formatShortTime, getInitials } from '../utils/format';

interface InboxViewProps {
  version: number;
  activeFilter: InboxViewFilter;
  onChangeFilter: (filter: InboxViewFilter) => void;
  legacyRows: ThreadRow[] | null;
  pendingDeleteIds: ReadonlySet<number>;
  otpVisible: boolean;
  vaultVisible: boolean;
  preferences: MessagingPreferences;
  selectedRows: ThreadRow[];
  onRegisterAll: (load: () => Promise<ThreadRow[]>) => void;
  onToggleSelected: (row: ThreadRow) => void;
  onSelectAll: () => void;
  onAction: (action: SwipeAction, rows: ThreadRow[]) => void;
  canAct: (action: SwipeAction, rows: ThreadRow[]) => boolean;
  pinned: ReactNode;
  replyFocus: number;
  companionReplyAvailable: boolean;
  companionKey?: string;
  simFilter: SimFilter;
  onChangeSimFilter: (sim: SimFilter) => void;
  searchQuery: string;
  debouncedQuery: string;
  onChangeSearch: (q: string) => void;
  selectedThread: ThreadRow | null;
  onSelectThread: (thread: ThreadRow | null) => void;
  onThreadPatched: (patch: Partial<ThreadRow>) => void;
  onChanged: () => void;
  counts: InboxTabCounts | null;
  caps: Capabilities;
  onCopyOtp: (code: string) => Promise<boolean>;
  completedReminderIds: number[];
  onToggleReminderDone: (smsId: number) => void;
  autoTranslateToEnglish: boolean;
  onLoadSample?: () => void;
  isLoadingSample: boolean;
  onGoToBackup: () => void;
  nowMs: number;
  textScale: number;
  operatingMode: OperatingMode;
  contacts: SavedContact[];
  contactsGranted: boolean;
  onSaveContact: (input: { name: string; phone: string }) => void;
  onOpenNewMessage: () => void;
  onOpenSimulate?: () => void;
}

const COLLECTIONS = ['RCS', 'Starred', 'Archived'] as const;
const NO_ROWS: ThreadRow[] = [];
const byNewest = (a: ThreadRow, b: ThreadRow) => b.latestTs - a.latestTs || b.threadId - a.threadId;

/** Row height: 24 px padding + 2 px slack, plus the text block (name 18.9 +
 *  2 + preview 2 x 16.85 + 4 + meta ~16 = ~75 px at scale 1), which grows
 *  with the text scale. 92 px fixed rows clipped the third line / meta. */
const ROW_BASE = 26;
const ROW_TEXT = 76;
const rowHeightFor = (scale: number) => Math.round(ROW_BASE + ROW_TEXT * scale);

function categoryAvatarClass(cat: Category): string {
  switch (cat) {
    case 'Personal':
      return 'bg-blue-50 text-blue-700 dark:bg-blue-950/70 dark:text-blue-300';
    case 'Transactions':
      return 'bg-emerald-50 text-emerald-700 dark:bg-emerald-950/70 dark:text-emerald-300';
    case 'Priority':
      return 'bg-amber-50 text-amber-800 dark:bg-amber-950/70 dark:text-amber-300';
    case 'Promotions':
      return 'bg-slate-100 text-slate-700 dark:bg-slate-800 dark:text-slate-300';
    case 'Spam':
      return 'bg-red-50 text-red-700 dark:bg-red-950/70 dark:text-red-300';
  }
}

interface RowProps {
  thread: ThreadRow;
  resolvedName: string;
  selected: boolean;
  autoTranslate: boolean;
  nowMs: number;
  rowHeight: number;
  onSelect: (t: ThreadRow) => void;
  onMenu: (t: ThreadRow) => void;
  onAction: InboxViewProps['onAction'];
  swipe: readonly [SwipeAction, SwipeAction];
  selectionMode: boolean;
  inboxTab: string;
}

const ThreadListRow = memo(function ThreadListRow({
  thread,
  resolvedName,
  selected,
  autoTranslate,
  nowMs,
  rowHeight,
  onSelect,
  onMenu,
  onAction,
  swipe,
  selectionMode,
  inboxTab,
}: RowProps) {
  const gesture = useInboxGesture(
    () => onMenu(thread),
    (action) => { if (!selectionMode) onAction(action, [thread]); },
    selectionMode ? 'none' : swipe[0], selectionMode ? 'none' : swipe[1]
  );
  const actionHint = INBOX_ACTIONS.find(({ id }) => id === (gesture.offset > 0 ? swipe[0] : swipe[1]));
  const tr = useTranslation(thread.preview || null);
  const needs = tr?.needsTranslation ?? false;
  const snippet = autoTranslate && needs && tr ? tr.translatedText : thread.preview;
  const txn = thread.latestTransaction;
  const rem = thread.latestReminder;
  const highlightMeta = thread.latestHasOtp
    ? 'Encrypted OTP'
    : txn
      ? `${txn.paymentMethod} ${txn.direction === 'Debit' ? '-' : '+'}${formatMoney(txn.amount, txn.currency)}`
      : rem
        ? rem.reference || rem.dateText || rem.kind
        : needs && tr
          ? `${tr.language.label} → EN`
          : null;

  return (
    <div className="relative group overflow-hidden">
      {gesture.offset !== 0 && actionHint && (
        <div aria-hidden="true" className={`absolute inset-0 flex items-center gap-2 px-4 text-xs font-bold bg-slate-100 dark:bg-slate-800 ${gesture.offset < 0 ? 'justify-end' : ''}`}>
          <actionHint.icon size={17} />{actionHint.label}
        </div>
      )}
      <button
      type="button"
      {...gesture.handlers}
      aria-pressed={selectionMode ? selected : undefined}
      onClick={() => {
        if (!gesture.suppressClick.current) onSelect(thread);
        gesture.suppressClick.current = false;
      }}
      style={{ height: rowHeight, transform: gesture.offset ? `translateX(${gesture.offset}px)` : undefined }}
      className={`relative touch-pan-y select-none w-full text-left px-4 py-3 flex items-start gap-3 transition-colors border-b border-slate-100/80 dark:border-slate-800/80 focus-visible:outline-2 focus-visible:outline-inset focus-visible:outline-blue-600 ${
        selected ? 'bg-blue-50 dark:bg-blue-950/70' : 'bg-white/60 dark:bg-slate-900/70 hover:bg-slate-50 dark:hover:bg-slate-800'
      }`}
    >
      <div
        aria-hidden="true"
        className={`w-9 h-9 rounded-full shrink-0 flex items-center justify-center text-xs font-semibold mt-0.5 ${categoryAvatarClass(
          thread.classification.category
        )}`}
      >
        {getInitials(resolvedName)}
      </div>

      <div className="min-w-0 flex-1 pr-7">
        <div className="flex items-baseline justify-between gap-2">
          <span
            className={`ts-name truncate ${
              thread.unreadCount > 0
                ? 'font-semibold text-slate-950 dark:text-white'
                : 'font-medium text-slate-800 dark:text-slate-200'
            }`}
          >
            {resolvedName}
          </span>
          <span className="text-[11px] font-mono tabular-nums text-slate-500 dark:text-slate-400 shrink-0">
            {formatShortTime(thread.latestTs, nowMs)}
          </span>
        </div>

        {/* Block-level clip box: -webkit-line-clamp alone let a sliver of a
            third line show on the phone (line-box rounding at scaled sizes). */}
        <div className="mt-0.5 ts-preview">
          <p
            className={`line-clamp-2 break-words ${
              thread.unreadCount > 0
                ? 'text-slate-800 dark:text-slate-200 font-medium'
                : 'text-slate-500 dark:text-slate-400'
            }`}
          >
            {thread.previewIsOutgoing ? `You: ${snippet}` : snippet}
          </p>
        </div>

        <div className="mt-1 flex items-center gap-1.5 text-[11px] text-slate-500 dark:text-slate-400 truncate">
          <span>{inboxTab}</span>
          <span aria-hidden="true">·</span>
          <span className={thread.isRcsCapable ? 'rounded bg-violet-100 px-1 font-bold text-violet-900 dark:bg-violet-950 dark:text-violet-200' : ''}>
            {thread.isRcsCapable ? 'RCS' : `SIM ${thread.simSlot + 1}`}
          </span>
          {highlightMeta && (
            <>
              <span aria-hidden="true">·</span>
              <span className="font-mono tabular-nums font-medium text-slate-700 dark:text-slate-300 truncate">
                {highlightMeta}
              </span>
            </>
          )}
          {thread.unreadCount > 0 && (
            <>
              <span aria-hidden="true">·</span>
              <span className="font-semibold text-blue-700 dark:text-blue-400 shrink-0">
                {thread.unreadCount} new
              </span>
            </>
          )}
        </div>
      </div>
      </button>
      <button type="button" aria-label={`Actions for ${resolvedName}`} onClick={() => onMenu(thread)}
        className="absolute right-2 top-7 rounded-lg p-1.5 text-slate-600 dark:text-slate-300 hover:bg-slate-100 dark:hover:bg-slate-800">
        <Ellipsis size={17} />
      </button>
    </div>
  );
});

function ThreadList({
  threads,
  hasMore,
  loadMore,
  selectedId,
  selectedRows,
  onMenu,
  onAction,
  swipe,
  autoTranslate,
  nowMs,
  onSelect,
  scrollRef,
  textScale,
  contacts,
  contactsGranted,
}: {
  threads: ThreadRow[];
  hasMore: boolean;
  loadMore: () => void;
  selectedId: number | null;
  selectedRows: ThreadRow[];
  onMenu: RowProps['onMenu'];
  onAction: RowProps['onAction'];
  swipe: RowProps['swipe'];
  autoTranslate: boolean;
  nowMs: number;
  onSelect: (t: ThreadRow) => void;
  scrollRef: React.RefObject<HTMLDivElement | null>;
  textScale: number;
  contacts: SavedContact[];
  contactsGranted: boolean;
}) {
  const rowHeight = rowHeightFor(textScale);
  const selectedIds = new Set(selectedRows.map((row) => row.threadId));
  const virt = useVirtualizer({
    count: threads.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => rowHeight,
    overscan: 8,
    getItemKey: (i) => threads[i].threadId,
    useFlushSync: false,
  });
  useEffect(() => {
    virt.measure();
  }, [rowHeight, virt]);
  const items = virt.getVirtualItems();
  const lastIndex = items.length ? items[items.length - 1].index : -1;

  useEffect(() => {
    if (hasMore && lastIndex >= Math.floor(threads.length * 0.7)) loadMore();
  }, [hasMore, lastIndex, threads.length, loadMore]);

  return (
    <div style={{ height: virt.getTotalSize(), position: 'relative', width: '100%' }}>
      {items.map((v) => {
        const t = threads[v.index];
        const savedName = resolveContactName(t.sender, contacts, contactsGranted);
        const resolvedName =
          savedName ??
          (looksLikePhoneNumber(t.sender) && !contactsGranted ? t.sender : t.displayName);
        return (
          <div
            key={v.key}
            className="vrow"
            style={{
              position: 'absolute',
              top: 0,
              left: 0,
              width: '100%',
              height: rowHeight,
              transform: `translateY(${v.start}px)`,
            }}
          >
            <ThreadListRow
              thread={t}
              resolvedName={resolvedName}
              selected={selectedIds.size > 0 ? selectedIds.has(t.threadId) : selectedId === t.threadId}
              selectionMode={selectedIds.size > 0}
              onMenu={onMenu}
              onAction={onAction}
              swipe={swipe}
              inboxTab={rowInboxTab(t, savedName !== null)}
              autoTranslate={autoTranslate}
              nowMs={nowMs}
              rowHeight={rowHeight}
              onSelect={onSelect}
            />
          </div>
        );
      })}
    </div>
  );
}

function InboxDesktopTools({ counts, onOpenSimulate, onLoadSample, isLoadingSample }: Pick<InboxViewProps,
  'counts' | 'onOpenSimulate' | 'onLoadSample' | 'isLoadingSample'>) {
  return (
    <aside aria-label="Inbox tools" className="hidden lg:flex w-48 shrink-0 flex-col gap-4 self-start bg-white dark:bg-slate-900 glass-panel rounded-3xl border border-slate-200 dark:border-slate-800 p-4">
      {counts && (
        <div className="space-y-1.5">
          <p className="text-xs font-bold">History storage</p>
          <p className="text-xs tabular-nums">{counts.totalMessages.toLocaleString('en-IN')} / {counts.capacity.toLocaleString('en-IN')}+</p>
          <progress aria-label="Stored SMS history" value={Math.min(counts.totalMessages, counts.capacity)} max={counts.capacity}
            className="block w-full h-2 accent-blue-700" />
        </div>
      )}
      {onOpenSimulate && (
        <button type="button" onClick={onOpenSimulate} className="flex items-center gap-2 text-xs font-semibold">
          <Sparkles size={14} />Simulate SMS
        </button>
      )}
      {onLoadSample && (
        <button type="button" onClick={onLoadSample} disabled={isLoadingSample} className="flex items-center gap-2 text-xs font-semibold disabled:opacity-50">
          <Database size={14} />{isLoadingSample ? 'Indexing sample SMS…' : 'Load 10,000 sample SMS'}
        </button>
      )}
    </aside>
  );
}

export function InboxView({
  version,
  activeFilter,
  onChangeFilter,
  legacyRows,
  pendingDeleteIds,
  otpVisible,
  vaultVisible,
  preferences,
  selectedRows,
  onRegisterAll,
  onToggleSelected,
  onSelectAll,
  onAction,
  canAct,
  pinned,
  replyFocus,
  companionReplyAvailable,
  companionKey,
  simFilter,
  onChangeSimFilter,
  searchQuery,
  debouncedQuery,
  onChangeSearch,
  selectedThread,
  onSelectThread,
  onThreadPatched,
  onChanged,
  counts,
  caps,
  onCopyOtp,
  completedReminderIds,
  onToggleReminderDone,
  autoTranslateToEnglish,
  onLoadSample,
  isLoadingSample,
  onGoToBackup,
  nowMs,
  textScale,
  operatingMode,
  contacts,
  contactsGranted,
  onSaveContact,
  onOpenNewMessage,
  onOpenSimulate,
}: InboxViewProps) {
  const collection = COLLECTIONS.find((entry) => entry === activeFilter);
  const backendFilter: InboxFilter = collection ?? 'All';
  const clientFilter = !collection && legacyRows !== null;
  const serverTab = !clientFilter ? INBOX_TABS.find((tab): tab is Exclude<InboxTab, 'Vault'> => tab === activeFilter && tab !== 'Vault') : undefined;
  const saved = useMemo(() => new Set(contactsGranted ? contacts.map((c) => c.normalizedPhone) : []), [contacts, contactsGranted]);
  const matchesTab = useCallback((row: ThreadRow) =>
    activeFilter === 'All' || rowInboxTab(row, saved.has(normalizePhone(row.sender))) === activeFilter,
  [activeFilter, saved]);
  const source = useThreadList(backendFilter, simFilter, debouncedQuery, version, serverTab, !clientFilter || !!debouncedQuery);
  const spam = useThreadList('Spam', simFilter, clientFilter ? debouncedQuery : '', version, undefined, clientFilter && !!debouncedQuery);
  const tabRows = useMemo(() => clientFilter
    ? (debouncedQuery ? [...source.threads, ...spam.threads] : legacyRows ?? NO_ROWS).filter(matchesTab).sort(byNewest)
    : source.threads, [clientFilter, debouncedQuery, source.threads, spam.threads, legacyRows, matchesTab]);
  const threads = tabRows.filter((row) => !pendingDeleteIds.has(row.threadId));
  const loading = (!clientFilter || !!debouncedQuery) && (source.loading || (clientFilter && spam.loading));
  const error = !clientFilter || debouncedQuery ? source.error ?? (clientFilter ? spam.error : null) : null;
  const { loadMore } = source;
  const hasMore = clientFilter ? false : source.hasMore;
  const listRef = useRef<HTMLDivElement>(null);
  const noFilters = !searchQuery && activeFilter === 'All' && simFilter === 'all';
  const companionMode = operatingMode === 'companion';
  const [menu, setMenu] = useState<ThreadRow | null>(null);
  const visibleTabs = INBOX_TABS.filter((tab) => {
    if (tab === 'All') return true;
    if (tab === 'Vault') return vaultVisible;
    return (counts?.tabs?.[tab] ?? 0) > 0 && (tab !== 'OTP' || otpVisible);
  });
  useBackLayer(menu !== null, () => setMenu(null));
  useEffect(() => { listRef.current?.scrollTo(0, 0); }, [activeFilter, simFilter, debouncedQuery]);
  useEffect(() => {
    onRegisterAll(async () => {
      if (clientFilter && !debouncedQuery) return tabRows;
    if (clientFilter) {
      const [all, promotions] = await Promise.all([collectThreads('All', simFilter, debouncedQuery), collectThreads('Spam', simFilter, debouncedQuery)]);
      return [...all, ...promotions].filter(matchesTab).sort(byNewest);
    }
      return collectThreads(backendFilter, simFilter, debouncedQuery, serverTab);
    });
  }, [onRegisterAll, clientFilter, tabRows, backendFilter, simFilter, debouncedQuery, serverTab, matchesTab]);

  const selectedResolvedName = useMemo(() => {
    if (!selectedThread) return null;
    const saved = resolveContactName(selectedThread.sender, contacts, contactsGranted);
    if (saved) return saved;
    if (looksLikePhoneNumber(selectedThread.sender) && !contactsGranted) {
      return selectedThread.sender;
    }
    return selectedThread.displayName;
  }, [selectedThread, contacts, contactsGranted]);

  const selectedIsUnsavedNumber = useMemo(() => {
    if (!selectedThread) return false;
    if (!looksLikePhoneNumber(selectedThread.sender)) return false;
    return !resolveContactName(selectedThread.sender, contacts, true);
  }, [selectedThread, contacts]);

  return (
    <div className="flex-1 flex min-h-0 overflow-hidden bg-slate-50 dark:bg-slate-950 glass:bg-transparent lg:p-3 lg:gap-3">
      {(counts || onOpenSimulate || onLoadSample) && <InboxDesktopTools counts={counts} onOpenSimulate={onOpenSimulate} onLoadSample={onLoadSample} isLoadingSample={isLoadingSample} />}

      {/* Pane 2: Thread List */}
      <section
        aria-label="Conversation list"
        className={`${
          selectedThread ? 'hidden md:flex' : 'flex'
        } w-full md:w-[360px] xl:w-[400px] shrink-0 flex-col bg-white dark:bg-slate-900 glass-panel lg:rounded-3xl border-r lg:border border-slate-200/80 dark:border-slate-800 min-h-0 overflow-hidden`}
      >
        <div className="flex items-center gap-1 px-3 py-2 overflow-x-auto border-b border-slate-200 dark:border-slate-800" aria-label="Inbox categories">
          {visibleTabs.map((tab) => (
            <button key={tab} type="button" onClick={() => onChangeFilter(tab)} aria-pressed={activeFilter === tab}
              className={`px-3 py-2 rounded-xl text-xs font-semibold whitespace-nowrap ${activeFilter === tab ? 'snipt-accent-bg snipt-accent-on-solid' : 'text-slate-700 bg-slate-100/90 dark:bg-slate-800 dark:text-slate-200'}`}>
              {tab}{tab !== 'All' && tab !== 'Vault' && <span className="ml-1 tabular-nums">{counts?.tabs?.[tab]}</span>}
            </button>
          ))}
        </div>

        <div className="flex items-center justify-between px-3 py-1.5 gap-2">
          <select aria-label="Inbox collections" value={collection ?? 'All'}
            onChange={(e) => onChangeFilter(e.target.value as InboxViewFilter)}
            className="rounded-lg px-1.5 py-1 bg-transparent font-semibold text-xs">
            <option value="All">Collections</option>
            {COLLECTIONS.map((entry) => <option key={entry} value={entry}>{entry === 'RCS' ? 'RCS Chats' : entry}</option>)}
          </select>
          {onOpenSimulate && <button type="button" className="lg:hidden rounded-lg px-2 py-1 text-xs font-semibold" onClick={onOpenSimulate}>Simulate SMS</button>}
        </div>

        <div className={`inbox-search relative shrink-0 mx-3 my-2 rounded-2xl focus-within:ring-2 focus-within:ring-blue-600 ${preferences['inbox.searchPosition'] === 'bottom' ? 'order-last' : ''}`}>
          <Search className="w-4 h-4 absolute left-3 top-1/2 -translate-y-1/2 pointer-events-none" aria-hidden="true" />
          <input type="search" aria-label="Search messages" value={searchQuery} onChange={(e) => onChangeSearch(e.target.value)}
            placeholder="Search messages" className="w-full bg-transparent pl-9 pr-8 py-2.5 text-sm font-medium rounded-2xl outline-none" />
          {searchQuery && <button type="button" onClick={() => onChangeSearch('')} aria-label="Clear search"
            className="absolute right-2 top-1/2 -translate-y-1/2 p-1"><X size={16} /></button>}
        </div>
        {pinned}

        {/* Thread rows (virtualized, keyset-paged) */}
        <div
          ref={listRef}
          data-pinch-text
          className="flex-1 overflow-y-auto smooth-scroll-layer pb-2"
        >
          {error ? (
            <div className="p-8 text-center text-xs text-red-700 dark:text-red-300" role="alert">
              Could not load conversations: {error}
            </div>
          ) : threads.length === 0 && !loading ? (
            <div className="p-8 text-center">
              <p className="text-sm font-medium text-slate-900 dark:text-slate-100">
                {noFilters ? 'No messages yet' : 'No matching conversations'}
              </p>
              <p className="mt-1 text-xs text-slate-500 dark:text-slate-400">
                {noFilters
                  ? 'Import an encrypted .mysms.enc backup to see your messages here.'
                  : 'Try another keyword or switch SIM filters.'}
              </p>
              {noFilters ? (
                <button
                  type="button"
                  onClick={onGoToBackup}
                  className="mt-4 px-3.5 py-2 text-xs font-semibold text-blue-700 dark:text-blue-400 bg-blue-50 dark:bg-blue-950/50 rounded-lg hover:bg-blue-100 dark:hover:bg-blue-950 transition-colors"
                >
                  Open Vault &amp; Backup
                </button>
              ) : (
                <button
                  type="button"
                  onClick={() => {
                    onChangeSearch('');
                    onChangeFilter('All');
                    onChangeSimFilter('all');
                  }}
                  className="mt-4 px-3.5 py-2 text-xs font-semibold text-blue-700 dark:text-blue-400 bg-blue-50 dark:bg-blue-950/50 rounded-lg hover:bg-blue-100 dark:hover:bg-blue-950 transition-colors"
                >
                  Clear filters
                </button>
              )}
            </div>
          ) : (
            <ThreadList
              threads={threads}
              hasMore={hasMore}
              loadMore={loadMore}
              selectedId={selectedThread?.threadId ?? null}
              autoTranslate={autoTranslateToEnglish}
              nowMs={nowMs}
              onSelect={selectedRows.length ? onToggleSelected : onSelectThread}
              selectedRows={selectedRows}
              onMenu={setMenu}
              onAction={onAction}
              swipe={[preferences['inbox.swipeLeftToRight'], preferences['inbox.swipeRightToLeft']]}
              scrollRef={listRef}
              textScale={textScale}
              contacts={contacts}
              contactsGranted={contactsGranted}
            />
          )}
        </div>
      </section>

      {/* Pane 3: Conversation & Engine Inspector */}
      <section
        aria-label="Active conversation"
        className={`${
          selectedThread ? 'flex' : 'hidden md:flex'
        } flex-1 min-w-0 flex-col bg-slate-50 dark:bg-slate-950 glass-panel lg:rounded-3xl lg:border border-slate-200/80 dark:border-slate-800 min-h-0 overflow-hidden`}
      >
        {!selectedThread ? (
          <div className="flex-1 flex flex-col items-center justify-center p-10 text-center">
            <h2 className="font-brand-italic text-3xl text-slate-900 dark:text-slate-100 tracking-tight">
              Select a conversation.
            </h2>
            <p className="mt-2.5 text-sm text-slate-500 dark:text-slate-400 max-w-sm leading-relaxed">
              Inspect encrypted OTPs, UPI and card spends, offline translations, and smart reminders — or start a new SMS with any contact.
            </p>
            <div className="mt-6 flex flex-wrap items-center justify-center gap-2.5">
              <button
                type="button"
                disabled={!caps.canSend}
                onClick={onOpenNewMessage}
                className="inline-flex items-center gap-1.5 px-4 py-2 text-xs font-semibold rounded-xl snipt-accent-bg snipt-accent-on-solid hover:opacity-90 transition-opacity whitespace-nowrap"
              >
                <PenSquare className="w-3.5 h-3.5" aria-hidden="true" />
                <span>New Message</span>
              </button>
              {onOpenSimulate && (
                <button
                  type="button"
                  onClick={onOpenSimulate}
                  className="inline-flex items-center gap-1.5 px-4 py-2 text-xs font-medium rounded-xl border border-slate-200 dark:border-slate-700 bg-white/80 dark:bg-slate-900/80 text-slate-700 dark:text-slate-200 hover:bg-slate-50 dark:hover:bg-slate-800 transition-colors whitespace-nowrap"
                >
                  <Sparkles className="w-3.5 h-3.5" aria-hidden="true" />
                  <span>Simulate SMS</span>
                </button>
              )}
            </div>
            <p className="mt-8 font-mono text-[11px] text-slate-400 dark:text-slate-500">
              {companionMode
                ? 'RCS Companion Mode active · Google Messages keeps native E2E RCS'
                : 'Default SMS Mode · Native telephony SMS'}
            </p>
          </div>
        ) : (
          <ThreadPane
            key={selectedThread.threadId}
            thread={selectedThread}
            version={version}
            nowMs={nowMs}
            autoTranslateToEnglish={autoTranslateToEnglish}
            completedReminderIds={completedReminderIds}
            onToggleReminderDone={onToggleReminderDone}
            onCopyOtp={onCopyOtp}
            onBack={() => onSelectThread(null)}
            onChanged={onChanged}
            onThreadPatched={onThreadPatched}
            caps={caps}
            companionMode={companionMode}
            resolvedContactName={selectedResolvedName}
            isUnsavedNumber={selectedIsUnsavedNumber}
            onSaveContact={onSaveContact}
            preferences={preferences}
            replyFocus={replyFocus}
            companionReplyAvailable={companionReplyAvailable}
            companionKey={companionKey}
          />
        )}
      </section>
      {menu && <InboxActionMenu name={menu.displayName} close={() => setMenu(null)}
        select={() => { onToggleSelected(menu); setMenu(null); }}
        selectAll={() => { onSelectAll(); setMenu(null); }}
        action={(action) => { onAction(action, [menu]); setMenu(null); }}
        disabled={(action) => !canAct(action, [menu])} />}
    </div>
  );
}
