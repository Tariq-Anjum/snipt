import { Inbox, IndianRupee, PenSquare, Settings, TrendingUp, Wallet } from 'lucide-react';
import type { ReactNode } from 'react';
import type { SimFilter } from '../api';
import { SniptGlassIcon } from './SniptGlassIcon';

export type ActiveTab = 'inbox' | 'finance' | 'budget' | 'stocks' | 'reminders' | 'settings';
export type DesignStyle = 'glass' | 'solid';
export type ColorPalette = 'glass-os' | 'emerald' | 'warm-sand' | 'midnight' | 'monochrome' | 'rosewood' | 'lagoon';

const NAV_ITEMS = [
  { id: 'inbox', label: 'Inbox', icon: Inbox },
  { id: 'finance', label: 'Finance', icon: IndianRupee },
  { id: 'budget', label: 'Budget', icon: Wallet },
  { id: 'stocks', label: 'Stocks', icon: TrendingUp },
  { id: 'settings', label: 'Settings', icon: Settings },
] as const;

export function TopBar({
  activeTab, onSelectTab, onOpenNewMessage, unreadCount, designStyle,
  onOpenSettings, sim, simSlots, onChangeSim, selection,
}: {
  activeTab: ActiveTab;
  onSelectTab: (tab: ActiveTab) => void;
  onOpenNewMessage?: () => void;
  unreadCount: number;
  designStyle: DesignStyle;
  onOpenSettings: () => void;
  sim: SimFilter;
  simSlots: number;
  onChangeSim: (value: SimFilter) => void;
  selection?: ReactNode;
}) {
  return (
    <header className="relative z-30 h-14 shrink-0 bg-white dark:bg-slate-900 glass-chrome border-b border-slate-200 dark:border-slate-800 flex items-center justify-between px-4">
      <button type="button" onClick={() => onSelectTab('inbox')} aria-label="Snipt home" className="flex items-center gap-2">
        <SniptGlassIcon size={30} variant={designStyle} />
        <span className="font-brand-italic text-[1.65rem] leading-none font-extrabold snipt-accent-text">snipt</span>
      </button>
      <div className="flex items-center gap-2">
        {activeTab === 'inbox' && (
          <select aria-label="SIM filter" value={sim} onChange={(e) => onChangeSim(e.target.value === 'all' ? 'all' : e.target.value === '0' ? 0 : 1)}
            className="rounded-lg border border-slate-200 dark:border-slate-700 bg-transparent px-2 py-1.5 text-xs font-semibold">
            <option value="all">All SIMs</option>
            <option value="0">SIM 1</option>
            {simSlots > 1 && <option value="1">SIM 2</option>}
          </select>
        )}
        <button type="button" onClick={onOpenSettings} aria-label="Settings" className="grid size-10 place-items-center rounded-full hover:bg-slate-100 dark:hover:bg-slate-800">
          <Settings size={20} aria-hidden="true" />
        </button>
        {onOpenNewMessage && (
          <button type="button" onClick={onOpenNewMessage} aria-label="New SMS"
            className="flex min-h-9 items-center gap-1.5 rounded-xl px-2.5 snipt-accent-bg snipt-accent-on-solid glass-cta text-xs font-semibold">
            <PenSquare size={16} aria-hidden="true" /><span className="hidden sm:inline">New SMS</span>
          </button>
        )}
      </div>
      {selection}
      {unreadCount > 0 && <span className="sr-only">{unreadCount} unread messages</span>}
    </header>
  );
}

export function BottomNav({ activeTab, onSelectTab, showStocks, unreadCount = 0 }: {
  activeTab: ActiveTab;
  onSelectTab: (tab: ActiveTab) => void;
  showStocks: boolean;
  /** Unread messages, shown as a badge on Inbox. */
  unreadCount?: number;
}) {
  return (
    <nav aria-label="Primary navigation" className="app-bottom-nav z-30 shrink-0 min-h-14 safe-bottom bg-white dark:bg-slate-900 glass-chrome glass-dock border-t border-slate-200 dark:border-slate-800 flex justify-center">
      {NAV_ITEMS.filter(({ id }) => id !== 'stocks' || showStocks).map(({ id, label, icon: Icon }) => (
        <button key={id} type="button" onClick={() => onSelectTab(id)} aria-current={activeTab === id ? 'page' : undefined}
          className={`min-h-14 flex-1 max-w-32 flex flex-col items-center justify-center gap-1 text-[11px] font-semibold ${activeTab === id ? 'snipt-accent-text' : 'text-slate-600 dark:text-slate-400'}`}>
          <span className="relative">
            <Icon size={20} aria-hidden="true" />
            {id === 'inbox' && unreadCount > 0 && (
              <span aria-label={`${unreadCount} unread`}
                className="absolute -top-1.5 left-3 min-w-4 rounded-full px-1 text-center text-[10px] font-bold leading-4 snipt-accent-bg snipt-accent-on-solid">
                {unreadCount > 99 ? '99+' : unreadCount}
              </span>
            )}
          </span>
          {label}
        </button>
      ))}
    </nav>
  );
}
