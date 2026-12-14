import { LazyMotion, MotionConfig, domAnimation, m } from 'motion/react';
import { Suspense, lazy, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  applyCleanup,
  budgetStats as fetchBudgetStats,
  capabilities,
  deleteMessages,
  financeSummary as fetchFinanceSummary,
  getSettings,
  getThread,
  inboxCounts as fetchInboxCounts,
  messagesPage,
  ingestIncoming,
  isTauri,
  markRead,
  otpItems as fetchOtpItems,
  powerSaveActive,
  purgeExpiredOtps,
  queueOutgoing,
  reminders as fetchReminders,
  setBackHandler,
  setBudget,
  setBudgetPeriod,
  setCycle,
  setReminderDone,
  threadsPage,
  vaultThreadIds,
  weeklyScan as fetchWeeklyScan,
  DEFAULT_BUDGET_PERIOD,
  DEFAULT_CYCLE_CONFIG,
  PENDING_CAPABILITIES,
  type BudgetPeriod,
  type BudgetCategoryId,
  type BudgetLimits,
  type BudgetPlannerSummary,
  type Capabilities,
  type CleanupBucketId,
  type CloudBackupProvider,
  type FinanceSummary,
  type IncomingSms,
  type NotificationPayload,
  type OtpItemView,
  type PaymentCycleConfig,
  type PaymentMethod,
  type ReminderItem,
  type SimFilter,
  type ThreadRow,
  type WeeklyScanReport,
} from './api';
import { devImportSeed } from './api/dev';
import {
  acquireVaultSecure,
  copySensitive,
  getWidgetEpoch,
  importMissing,
  onNativeEvents,
  openUrl,
  requestDefaultSmsRole,
  setSecure,
  setSystemBars,
  syncWidgetContacts,
  takeComposeDraft,
  updateWidgets,
  type ComposeDraft,
} from './api/telephony';
import { buildWidgetSnapshot, paletteAccent, savedContactsMirror, WIDGET_TABS } from './api/widgetSnapshot';
import { DEFAULT_BUDGET_LIMITS } from './engine/budget';
import {
  loadContacts,
  loadContactsPermission,
  saveContacts,
  saveContactsPermission,
  upsertContact,
  type SavedContact,
} from './engine/contacts';
import type { ManualTransaction, SavingsGoal, TransactionOverride } from './engine/personalFinance';
import type { StockTrade } from './engine/stocks';
import {
  ConfirmDefaultSmsModal,
  SettingsSheet,
  type OperatingMode,
  type ThemeMode,
} from './components/SettingsSheet';
import { installPinchTextScale, useTextScale } from './utils/textScale';
import { FinanceView } from './components/FinanceView';
import { InboxView } from './components/InboxView';
import { NewMessageModal } from './components/NewMessageModal';
import { NotificationBanner } from './components/NotificationBanner';
import { UpdateOffer, useAppUpdate } from './components/AppUpdate';
import { RemindersView } from './components/RemindersView';
import { StocksView } from './components/StocksView';
import {
  BottomNav,
  TopBar,
  type ActiveTab,
  type ColorPalette,
  type DesignStyle,
} from './components/TopBar';
import { useDebounced } from './hooks/data';
import { useInboxTabs } from './hooks/useInboxTabs';
import { usePortfolio } from './hooks/usePortfolio';
import type { InboxViewFilter } from './api/inboxTabs';
import { otpTabExpires } from './api/inboxTiming';
import { androidCommand, type Permission, type SwipeAction } from './api/messagingPreferences';
import { useMessagingPreferences } from './hooks/useMessagingPreferences';
import { useAndroidMessaging } from './hooks/useAndroidMessaging';
import { useInboxSelection } from './hooks/useInboxSelection';
import { useInboxDelete } from './hooks/useInboxDelete';
import { FloatingStatusStack, InboxSelectionBar, companionDeleteNotice, isAndroidCompanion } from './components/InboxActions';
import { ManualVault } from './components/ManualVault';
import { PinnedReminders } from './components/PinnedReminders';
import { popBack, subscribeBack, useBackLayer } from './utils/backStack';
import {
  glassSupported,
  installScrollFlags,
  prefersReducedTransparency,
  startFrameGuard,
} from './utils/perf';

const SimulateSmsModal = import.meta.env.DEV
  ? lazy(() =>
      import('./components/SimulateSmsModal').then((mod) => ({
        default: mod.SimulateSmsModal,
      }))
    )
  : null;

// Dev-only deep links for store screenshots (`?tab=finance&settings=1&open=1`);
// import.meta.env.DEV is false in release builds, so this is stripped there.
const DEV_SHOT = import.meta.env.DEV ? new URLSearchParams(window.location.search) : null;
if (DEV_SHOT?.get('shot') === '1') {
  // Capture tools paint only what is laid out: render every bubble.
  const style = document.createElement('style');
  style.textContent = '.msg-row{content-visibility:visible!important}*{scrollbar-width:none!important}';
  document.head.appendChild(style);
  // `&delay=<url>`: a slow 1px image holds the page's load event (which a
  // headless --screenshot waits for) until async views have rendered.
  const delay = DEV_SHOT.get('delay');
  if (delay) {
    const img = document.createElement('img');
    img.src = delay;
    img.style.cssText = 'position:fixed;width:1px;height:1px;opacity:0';
    document.body.appendChild(img);
  }
}
const devTab = (): ActiveTab => {
  const t = DEV_SHOT?.get('tab');
  return t === 'finance' || t === 'budget' || t === 'stocks' || t === 'reminders' ? t : 'inbox';
};

const THEME_KEY = 'snipt-theme-v1';
const STYLE_KEY = 'snipt-design-style-v1';
const PREFS_KEY = 'snipt-prefs-v1';

// UI-only preferences. Data state (reminder completion, billing cycles, budget)
// lives in the Rust core and is read through commands, never mirrored here.
interface Prefs {
  scanScheduleDay: string;
  autoTranslateToEnglish: boolean;
  preferredCloudProvider: CloudBackupProvider;
  lastBackupAtMs: number | null;
  /** Android: FLAG_SECURE on every screen (S13 global option). */
  secureScreen: boolean;
  /** Dark mode uses true black (OLED) instead of navy. */
  pureBlack: boolean;
  /** Android widget shows message text (off = sender names only). */
  widgetPreviews: boolean;
  /** 5 curated accent & atmospheric themes. */
  colorPalette: ColorPalette;
  /** Companion Mode (default, keeps Google Messages RCS) vs Default SMS App. */
  operatingMode: OperatingMode;
}

const VALID_PALETTES: ColorPalette[] = [
  'glass-os',
  'emerald',
  'warm-sand',
  'midnight',
  'monochrome',
  'rosewood',
  'lagoon',
];

const DEFAULT_PREFS: Prefs = {
  scanScheduleDay: 'Every Sunday · 9:00 AM',
  autoTranslateToEnglish: true,
  preferredCloudProvider: 'device_picker',
  lastBackupAtMs: null,
  secureScreen: false,
  pureBlack: true,
  widgetPreviews: true,
  colorPalette: 'glass-os',
  operatingMode: 'companion',
};

function loadPrefs(): Prefs {
  try {
    const raw = window.localStorage.getItem(PREFS_KEY);
    if (raw) {
      const p = JSON.parse(raw) as Partial<Prefs>;
      const palette =
        p.colorPalette && VALID_PALETTES.includes(p.colorPalette)
          ? p.colorPalette
          : DEFAULT_PREFS.colorPalette;
      const opMode: OperatingMode =
        p.operatingMode === 'default_sms' || p.operatingMode === 'companion'
          ? p.operatingMode
          : DEFAULT_PREFS.operatingMode;
      return {
        scanScheduleDay: p.scanScheduleDay ?? DEFAULT_PREFS.scanScheduleDay,
        autoTranslateToEnglish: p.autoTranslateToEnglish ?? DEFAULT_PREFS.autoTranslateToEnglish,
        preferredCloudProvider: p.preferredCloudProvider ?? DEFAULT_PREFS.preferredCloudProvider,
        lastBackupAtMs: p.lastBackupAtMs ?? DEFAULT_PREFS.lastBackupAtMs,
        secureScreen: p.secureScreen === true,
        pureBlack: p.pureBlack ?? DEFAULT_PREFS.pureBlack,
        widgetPreviews: p.widgetPreviews ?? DEFAULT_PREFS.widgetPreviews,
        colorPalette: palette,
        operatingMode: opMode,
      };
    }
  } catch {
    // ignore malformed storage
  }
  return DEFAULT_PREFS;
}

// Theme follows the system unless the user picked one. v1 stored only an
// explicit 'light'/'dark' (defaulting to light), so a stored v1 value is
// ignored: everyone starts on 'system' once.
const THEME_MODE_KEY = 'snipt-theme-mode-v2';

function getInitialThemeMode(): ThemeMode {
  try {
    const saved = window.localStorage.getItem(THEME_MODE_KEY);
    if (saved === 'system' || saved === 'dark' || saved === 'light') return saved;
  } catch {
    // ignore
  }
  return 'system';
}

function systemDark(): boolean {
  try {
    return window.matchMedia('(prefers-color-scheme: dark)').matches;
  } catch {
    return false;
  }
}

function useSystemDark(): boolean {
  const [dark, setDark] = useState(systemDark);
  useEffect(() => {
    let mq: MediaQueryList;
    try {
      mq = window.matchMedia('(prefers-color-scheme: dark)');
    } catch {
      return;
    }
    const on = () => setDark(mq.matches);
    mq.addEventListener('change', on);
    return () => mq.removeEventListener('change', on);
  }, []);
  return dark;
}

function getInitialDesignStyle(): DesignStyle {
  try {
    const saved = window.localStorage.getItem(STYLE_KEY);
    if (saved === 'glass' || saved === 'solid') return saved;
  } catch {
    // ignore
  }
  return 'glass';
}

export default function App() {
  const [prefs, setPrefs] = useState<Prefs>(() => loadPrefs());
  const [cycleConfig, setCycleConfig] = useState<PaymentCycleConfig>(() => ({
    ...DEFAULT_CYCLE_CONFIG,
  }));
  const [onlyActiveCycle, setOnlyActiveCycle] = useState(true);
  const [financeSection, setFinanceSection] = useState<'overview' | 'cycles' | 'balances'>('overview');
  const [themeMode, setThemeMode] = useState<ThemeMode>(() => getInitialThemeMode());
  const sysDark = useSystemDark();
  const theme: 'light' | 'dark' =
    themeMode === 'system' ? (sysDark ? 'dark' : 'light') : themeMode;
  const [settingsOpen, setSettingsOpen] = useState(() => DEV_SHOT?.get('settings') === '1');
  const [settingsGroup, setSettingsGroup] = useState('');
  const [budgetPeriod, setBudgetPeriodState] = useState<BudgetPeriod>(DEFAULT_BUDGET_PERIOD);
  const textScale = useTextScale();
  const [designStyle, setDesignStyle] = useState<DesignStyle>(() => getInitialDesignStyle());
  const [degraded, setDegraded] = useState(
    () => !glassSupported() || prefersReducedTransparency()
  );
  const [notice, setNotice] = useState<string | null>(null);
  const [caps, setCaps] = useState<Capabilities>(PENDING_CAPABILITIES);
  const platform = caps.platform;

  const [version, setVersion] = useState(0);
  const bump = useCallback(() => setVersion((v) => v + 1), []);

  const [activeTab, setActiveTab] = useState<ActiveTab>(devTab);
  const [inboxFilter, setInboxFilter] = useState<InboxViewFilter>('All');
  const [simFilter, setSimFilter] = useState<SimFilter>('all');
  const [searchQuery, setSearchQuery] = useState('');
  const debouncedQuery = useDebounced(searchQuery, 150);
  const [selectedThread, setSelectedThread] = useState<ThreadRow | null>(null);
  const [simulateOpen, setSimulateOpen] = useState(false);
  const [newMessageOpen, setNewMessageOpen] = useState(false);
  const [forwardText, setForwardText] = useState('');
  const [replyFocus, setReplyFocus] = useState(0);
  // Vault: the conversations waiting to be moved in are kept as ids only.
  const [vaultPending, setVaultPending] = useState<number[]>([]);
  const [vaultIds, setVaultIds] = useState<number[]>([]);
  const [vaultMovesPending, setVaultMovesPending] = useState(0);
  const [latestNotification, setLatestNotification] = useState<NotificationPayload | null>(
    null
  );
  const [nowMs, setNowMs] = useState(() => Date.now());
  const [isLoadingSample, setIsLoadingSample] = useState(false);
  const [clipboardClearSecondsLeft, setClipboardClearSecondsLeft] = useState<number | null>(null);

  // Contacts, Stocks, and Personal Finance local offline stores
  const [localContacts, setContacts] = useState<SavedContact[]>(() => loadContacts());
  const [localContactsGranted, setContactsGranted] = useState<boolean>(() => loadContactsPermission());
  const portfolio = usePortfolio(version, setNotice);
  const invalidateStocks = portfolio.invalidateStocks;
  const onVaultChanged = useCallback(() => {
    invalidateStocks();
    bump();
  }, [bump, invalidateStocks]);
  const onVaultMoving = useCallback((moving: boolean) => {
    setVaultMovesPending((count) => count + (moving ? 1 : -1));
    if (!moving) onVaultChanged();
  }, [onVaultChanged]);
  const stockTrades = useMemo(() => vaultMovesPending ? [] : portfolio.data.stockTrades.filter((trade) => !trade.hidden),
    [vaultMovesPending, portfolio.data.stockTrades]);
  const stockLtpMap = useMemo(() => Object.fromEntries(
    Object.entries(portfolio.data.stockLtp).map(([symbol, quote]) => [symbol, quote.price])), [portfolio.data.stockLtp]);
  const { manualTransactions, txnOverrides, savingsGoals, epfBalance } = {
    manualTransactions: portfolio.data.manualTransactions,
    txnOverrides: portfolio.data.txnOverrides,
    savingsGoals: portfolio.data.savingsGoals,
    epfBalance: portfolio.data.epfBalance ?? 0,
  };

  const [finance, setFinance] = useState<FinanceSummary | null>(null);
  const [financeHistory, setFinanceHistory] = useState<FinanceSummary | null>(null);
  const [budget, setBudgetState] = useState<BudgetPlannerSummary | null>(null);
  const [otps, setOtps] = useState<OtpItemView[]>([]);
  const [scan, setScan] = useState<WeeklyScanReport | null>(null);
  const [reminders, setReminders] = useState<ReminderItem[]>([]);
  const [remindersLoading, setRemindersLoading] = useState(true);


  const glassActive = designStyle === 'glass' && !degraded;

  const patchPrefs = (patch: Partial<Prefs>) =>
    setPrefs((prev) => {
      const next = { ...prev, ...patch };
      try {
        window.localStorage.setItem(PREFS_KEY, JSON.stringify(next));
      } catch {
        // ignore quota/private-mode errors
      }
      return next;
    });

  // ---- platform + back-stack --------------------------------------------
  // A failed capabilities call keeps the fail-closed 'pending' platform, so
  // retry with backoff and then offer a manual retry (R5 optional) instead
  // of leaving vault and backup controls disabled with no explanation.
  const [capsError, setCapsError] = useState(false);
  const capsAttempt = useRef(0);
  const refreshCaps = useCallback(() => {
    capabilities()
      .then((c) => {
        capsAttempt.current = 0;
        setCapsError(false);
        setCaps(c);
        if (c.platform === 'android') {
          const operatingMode = c.defaultSmsRole ? 'default_sms' : 'companion';
          setPrefs((prev) => prev.operatingMode === operatingMode ? prev : { ...prev, operatingMode });
        }
      })
      .catch(() => {
        const n = ++capsAttempt.current;
        if (n <= 3) window.setTimeout(refreshCaps, 500 * 3 ** (n - 1));
        else setCapsError(true);
      });
  }, []);
  useEffect(refreshCaps, [refreshCaps]);

  const android = useAndroidMessaging(platform, refreshCaps, bump);
  const update = useAppUpdate(isTauri() && (platform === 'android' || platform === 'linux') ? platform : null);
  const phoneContactsGranted = platform === 'android' ? !!android.status?.contactsGranted : localContactsGranted;
  // Contacts saved inside Snipt stay visible when the phone's contacts permission is denied; the phone's own
  // contacts join them only when it is granted. Name lookups therefore use the merged list (always "readable").
  const contactsGranted = platform === 'android' || localContactsGranted;
  const contacts = useMemo(() => {
    if (platform !== 'android') return localContactsGranted ? localContacts : [];
    const byNumber = new Map((phoneContactsGranted ? android.phoneContacts : []).map((contact) => [contact.normalizedPhone, contact]));
    for (const contact of localContacts) {
      if (!/^c[1-7]$/.test(contact.id)) byNumber.set(contact.normalizedPhone, contact);
    }
    return [...byNumber.values()];
  }, [platform, phoneContactsGranted, localContactsGranted, localContacts, android.phoneContacts]);
  const { preferences, setPreference, nativePrefsSupported } = useMessagingPreferences(platform, caps.defaultSmsRole, prefs.colorPalette, themeMode);
  const { counts } = useInboxTabs(simFilter, version);
  const anySim = useInboxTabs('all', version, simFilter !== 'all');
  const otpExpires = otpTabExpires(counts?.newestOtpMs ?? 0);
  const otpVisible = otpExpires > Date.now();
  const vaultVisible = vaultIds.length > 0 || vaultPending.length > 0;
  const showStocks = stockTrades.length > 0 ||
    ((simFilter === 'all' ? counts : anySim.counts)?.tabs?.Trading ?? 0) > 0;
  const clearVaultPending = useCallback(() => setVaultPending([]), []);
  useEffect(() => {
    let live = true;
    vaultThreadIds().then((ids) => live && setVaultIds(ids)).catch(() => {});
    return () => { live = false; };
  }, [version]);
  const selection = useInboxSelection(`${activeTab}:${inboxFilter}:${simFilter}:${debouncedQuery}`);
  const inboxDelete = useInboxDelete(bump, setNotice);
  const pendingDeleteIds = useMemo(() => new Set(inboxDelete.pending.map((row) => row.threadId)), [inboxDelete.pending]);
  const toggleSelection = (row: ThreadRow) => {
    const existing = selection.rows.some((current) => current.threadId === row.threadId);
    selection.select(existing ? selection.rows.filter((current) => current.threadId !== row.threadId) : [...selection.rows, row]);
  };
  const [allSelected, setAllSelected] = useState<{ rows: ThreadRow[]; truncated: boolean }>({ rows: [], truncated: false });
  const selectAll = async () => {
    if (!selection.loadAll) return;
    try {
      const { rows: loaded, truncated } = await selection.loadAll();
      const rows = loaded.filter((row) => !pendingDeleteIds.has(row.threadId));
      selection.select(rows);
      setAllSelected({ rows, truncated });
      if (truncated) setNotice(`Selected the first ${rows.length.toLocaleString('en-IN')} conversations. More match, so this is not everything.`);
    } catch { setNotice('Could not select the conversations in this tab.'); }
  };
  const selectedIds = new Set(selection.rows.map((row) => row.threadId));
  // "All selected" is only ever claimed for a complete list.
  const selectedAll = !allSelected.truncated && allSelected.rows.length > 0 && selectedIds.size === allSelected.rows.length &&
    allSelected.rows.every((row) => selectedIds.has(row.threadId));

  useEffect(() => {
    if (!otpExpires) return;
    const timer = setTimeout(() => setNowMs(Date.now()), Math.max(0, otpExpires - Date.now()));
    return () => clearTimeout(timer);
  }, [otpExpires]);
  useEffect(() => {
    if (!counts || inboxFilter === 'All') return;
    if (inboxFilter === 'Vault' || inboxFilter === 'RCS' || inboxFilter === 'Archived' || inboxFilter === 'Starred') return;
    if ((counts.tabs?.[inboxFilter] ?? 0) === 0 || (inboxFilter === 'OTP' && !otpVisible)) setInboxFilter('All');
  }, [counts, inboxFilter, otpVisible]);
  useBackLayer(activeTab === 'inbox' && inboxFilter === 'Vault', () => changeInboxFilter('All'));
  useBackLayer(selection.rows.length > 0, () => selection.select([]));

  function openSettings(group = '') {
    setSettingsGroup(group);
    setSettingsOpen(true);
  }
  function navigate(tab: ActiveTab) {
    if (tab === 'settings') { openSettings(); return; }
    if (tab === 'finance') setFinanceSection('overview');
    setSelectedThread(null);
    setReplyFocus(0);
    if (inboxFilter === 'Vault') { setInboxFilter('All'); setVaultPending([]); }
    if (tab !== 'inbox') setVaultPending([]);
    setActiveTab(tab);
  }
  function changeInboxFilter(filter: InboxViewFilter) {
    setSelectedThread(null);
    if (filter !== 'Vault') setVaultPending([]);
    setInboxFilter(filter);
  }

  async function grantPermissions(set: Permission[]) {
    try { await android.grant(set); }
    catch { setNotice('This Android build could not request the selected permissions.'); }
  }

  async function openAndroidSettings(command: string, args?: Record<string, unknown>) {
    try { await androidCommand(platform, command, args); }
    catch { setNotice('This Android build could not open that system setting.'); }
  }

  function canInboxAct(action: SwipeAction, rows: ThreadRow[]) {
    if (!rows.length) return false;
    const [row] = rows;
    if (action === 'delete') return !caps.readOnly;
    if (action === 'vault') return platform === 'android';
    if (action === 'forward') return caps.canSend && rows.length === 1;
    if (action === 'reply') return (caps.canSend ||
      (platform === 'android' && row.isRcsCapable && prefs.operatingMode === 'companion' &&
        preferences['messaging.rcs.companion'] && !!android.status?.notificationListenerEnabled)) && rows.length === 1 &&
      row.senderKind.type !== 'DltHeader' && row.senderKind.type !== 'Alphanumeric';
    return false;
  }

  function inboxAction(action: SwipeAction, rows: ThreadRow[]) {
    if (action === 'none') return;
    if (!canInboxAct(action, rows)) {
      setNotice('This action is unavailable for the selected conversations.');
      return;
    }
    selection.select([]);
    const [row] = rows;
    if (action === 'reply') {
      setSelectedThread(row);
      setReplyFocus((value) => value + 1);
    } else if (action === 'forward') {
      void messagesPage(row.threadId, null, 1).then(({ messages }) => {
        const body = messages[0]?.sms.id === row.latestMessageId ? messages[0].sms.body : row.preview;
        if (!body.trim()) { setNotice('This message has no text to forward.'); return; }
        setForwardText(body);
        setNewMessageOpen(true);
      }).catch(() => setNotice('Could not load the message to forward.'));
    } else if (action === 'delete') {
      setSelectedThread(null);
      inboxDelete.queue(rows);
    } else {
      setVaultPending(rows.map((row) => row.threadId));
      setSelectedThread(null);
      setInboxFilter('Vault');
    }
  }

  // Android: receivers / notification actions change the store with the UI
  // open; a draft from another app (SENDTO) opens the compose sheet.
  const [draft, setDraft] = useState<ComposeDraft | null>(null);
  useEffect(() => {
    if (platform !== 'android') return;
    const pull = () =>
      takeComposeDraft(platform).then(({ draft: d, tab, threadId }) => {
        if (d) setDraft(d);
        if (tab === 'compose') {
          setSelectedThread(null);
          setSettingsOpen(false);
          setInboxFilter('All');
          setVaultPending([]);
          setActiveTab('inbox');
          setNewMessageOpen(true);
        } else if (tab === 'settings') {
          setSelectedThread(null);
          setNewMessageOpen(false);
          setSettingsGroup('Permissions');
          setSettingsOpen(true);
        } else if (tab) {
          setSelectedThread(null);
          setSettingsOpen(false);
          setNewMessageOpen(false);
          setInboxFilter('All');
          setVaultPending([]);
          setActiveTab(tab);
          if (tab === 'inbox' && threadId !== null) {
            setSearchQuery('');
            setReplyFocus(0);
            getThread(threadId)
              .then((row) => {
                if (row) setSelectedThread(row);
              })
              .catch(() => {});
          }
        }
      });
    pull();
    return onNativeEvents({
      'sms-received': bump,
      'sms-changed': bump,
      'send-status': bump,
      compose: pull,
    });
  }, [platform, bump]);

  // FLAG_SECURE while the OTP vault screen is showing. Its reveal controls
  // stay disabled until the native flag is confirmed (vaultSecure), and
  // nothing is acquired while the platform is still pending (fail closed:
  // the startup placeholder never counts as a confirmed platform).
  const [vaultSecure, setVaultSecure] = useState(false);
  useEffect(() => {
    setVaultSecure(false);
    if (activeTab !== 'reminders' || platform === 'pending') return;
    let release: (() => void) | null = null;
    let live = true;
    acquireVaultSecure(platform).then((r) => {
      if (!live) {
        r?.();
        return;
      }
      release = r;
      setVaultSecure(r !== null);
      if (r === null) setNotice('Screen protection could not be turned on, so codes stay hidden.');
    });
    return () => {
      live = false;
      release?.();
    };
  }, [platform, activeTab]);

  // Global FLAG_SECURE preference (Android); re-applied on start.
  useEffect(() => {
    if (platform !== 'android') return;
    setSecure(platform, 'global', prefs.secureScreen).then((on) => {
      if (prefs.secureScreen && !on) setNotice('Screenshot blocking could not be turned on.');
    });
  }, [platform, prefs.secureScreen]);

  const [confirmDefaultModal, setConfirmDefaultModal] = useState(false);

  const handleRequestRole = async () => {
    try {
      await requestDefaultSmsRole(platform);
    } catch {
      setNotice('Snipt could not open the default SMS app setting.');
    }
    refreshCaps();
    bump();
  };

  const handleChangeOperatingMode = (mode: OperatingMode) => {
    if (platform === 'android') {
      if (mode === 'companion') void openAndroidSettings('open_default_sms_app_settings');
      return;
    }
    patchPrefs({ operatingMode: mode });
    setNotice(
      mode === 'companion'
        ? 'RCS Companion Mode active. Google Messages keeps native E2E RCS.'
        : 'Default SMS Mode selected. Google Messages RCS will turn off until switched back.'
    );
  };

  const openDefaultSmsConfirm = () => setConfirmDefaultModal(true);

  const handleConfirmDefaultSms = () => {
    setConfirmDefaultModal(false);
    handleChangeOperatingMode('default_sms');
    void handleRequestRole();
  };

  useEffect(() => subscribeBack((depth) => setBackHandler(depth > 0, platform)), [platform]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && popBack()) e.preventDefault();
    };
    window.addEventListener('keydown', onKey);
    let unlisten: (() => void) | undefined;
    if (isTauri()) {
      import('@tauri-apps/api/event')
        .then(({ listen }) => listen('back', () => popBack()))
        .then((u) => {
          unlisten = u;
        })
        .catch(() => {});
    }
    return () => {
      window.removeEventListener('keydown', onKey);
      unlisten?.();
    };
  }, []);

  useBackLayer(selectedThread !== null, () => setSelectedThread(null));
  useEffect(() => installPinchTextScale(), []);
  useBackLayer(simulateOpen, () => setSimulateOpen(false));
  useBackLayer(activeTab !== 'inbox', () => setActiveTab('inbox'));

  // ---- perf guards --------------------------------------------------------
  useEffect(() => installScrollFlags(), []);

  const degrade = useCallback((message: string) => {
    setDegraded((was) => {
      if (!was) setNotice(message);
      return true;
    });
  }, []);

  useEffect(() => {
    if (!glassActive) return;
    return startFrameGuard(() =>
      degrade('Scrolling was dropping frames, so Snipt switched to Crisp Solid for this session.')
    );
  }, [glassActive, degrade]);

  useEffect(() => {
    powerSaveActive(platform).then((on) => {
      if (on) degrade('Power saver is on, so Snipt switched to Crisp Solid.');
    });
  }, [platform, degrade]);

  useEffect(() => {
    if (!notice) return;
    const id = window.setTimeout(() => setNotice(null), 6000);
    return () => window.clearTimeout(id);
  }, [notice]);

  // ---- appearance ---------------------------------------------------------
  useEffect(() => {
    const root = document.documentElement;
    root.classList.toggle('dark', theme === 'dark');
    root.classList.toggle('amoled', prefs.pureBlack);
    root.setAttribute('data-palette', prefs.colorPalette);
    root.style.colorScheme = theme;
    // Status/navigation bar icons must contrast with the app background.
    void setSystemBars(platform, theme === 'light');
  }, [theme, prefs.pureBlack, prefs.colorPalette, platform]);

  useEffect(() => {
    try {
      window.localStorage.setItem(THEME_MODE_KEY, themeMode);
      window.localStorage.removeItem(THEME_KEY);
    } catch {
      // ignore
    }
  }, [themeMode]);

  useEffect(() => {
    try {
      window.localStorage.setItem(STYLE_KEY, designStyle);
    } catch {
      // ignore
    }
  }, [designStyle]);

  useEffect(() => {
    document.documentElement.classList.toggle('liquid-glass', glassActive);
  }, [glassActive]);

  useEffect(() => {
    const timer = window.setInterval(() => setNowMs(Date.now()), 60_000);
    return () => window.clearInterval(timer);
  }, []);

  // 30-second OTP clipboard countdown, shown only after a native Android
  // copy: the native side wipes exactly that clip (ownership token). The
  // web/Linux clipboard exposes text only, which cannot prove the clip is
  // still ours (the same text copied again elsewhere is indistinguishable),
  // so that path never auto-clears and tells the user instead.
  useEffect(() => {
    if (clipboardClearSecondsLeft === null) return;
    if (clipboardClearSecondsLeft <= 0) {
      setClipboardClearSecondsLeft(null);
      return;
    }
    const id = window.setTimeout(
      () => setClipboardClearSecondsLeft((s) => (s !== null ? s - 1 : null)),
      1000
    );
    return () => window.clearTimeout(id);
  }, [clipboardClearSecondsLeft]);

  // ---- data -----------------------------------------------------------------
  // Billing cycles are owned by the core.
  useEffect(() => {
    getSettings()
      .then((s) => {
        setCycleConfig(s.cycleConfig);
        if (s.budgetPeriod) setBudgetPeriodState(s.budgetPeriod);
      })
      .catch(() => {});
  }, []);

  // Dev screenshots: open the first conversation (`?open=1`).
  useEffect(() => {
    if (DEV_SHOT?.get('open') !== '1') return;
    threadsPage('All', 'all', null, 3)
      .then((p) => p.threads[Number(DEV_SHOT.get('idx') ?? 0)] && setSelectedThread(p.threads[Number(DEV_SHOT.get('idx') ?? 0)]))
      .catch(() => {});
  }, []);

  // Dev-seed builds only (VITE_DEV_SEED=1): fill an empty database once.
  useEffect(() => {
    if (import.meta.env.VITE_DEV_SEED !== '1') return;
    threadsPage('All', 'all', null, 1)
      .then((p) => (p.threads.length === 0 ? devImportSeed().then(bump) : undefined))
      .catch(() => {});
  }, [bump]);

  useEffect(() => {
    if (activeTab !== 'finance' && activeTab !== 'budget') return;
    let live = true;
    const history = fetchFinanceSummary(false);
    Promise.all([onlyActiveCycle ? fetchFinanceSummary(true) : history, fetchBudgetStats(onlyActiveCycle), history])
      .then(([f, b, all]) => {
        if (!live) return;
        setFinance(f);
        setFinanceHistory(all);
        setBudgetState(b);
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [activeTab, onlyActiveCycle, version]);

  useEffect(() => {
    if (activeTab !== 'reminders') return;
    let live = true;
    Promise.all([fetchOtpItems(), fetchWeeklyScan()])
      .then(([o, s]) => {
        if (!live) return;
        setOtps(o);
        setScan(s);
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [activeTab, version]);

  // Reminders feed the tab badge, so load them at startup and on changes.
  useEffect(() => {
    let live = true;
    fetchReminders()
      .then((r) => live && setReminders(r))
      .catch(() => {})
      .finally(() => live && setRemindersLoading(false));
    return () => {
      live = false;
    };
  }, [version]);

  const completedReminderIds = reminders.filter((r) => r.isDone).map((r) => r.smsId);

  // ---- handlers ---------------------------------------------------------------
  const handleJumpToThread = useCallback(async (threadId: number) => {
    setActiveTab('inbox');
    setInboxFilter('All');
    setSearchQuery('');
    setReplyFocus(0);
    let row = null;
    try {
      row = await getThread(threadId);
    } catch (e) {
      // The core refuses a conversation that is in the locked Vault; everything else stays silent as before.
      if (e instanceof Error && e.message.includes('vault_locked')) setNotice('That conversation is in the Vault. Unlock the Vault to open it.');
    }
    if (row) setSelectedThread(row);
  }, []);

  const handleToggleReminderDone = (smsId: number) => {
    const done = !reminders.find((r) => r.smsId === smsId)?.isDone;
    setReminders((prev) =>
      prev
        .map((r) => (r.smsId === smsId ? { ...r, isDone: done } : r))
        .sort((a, b) => Number(a.isDone) - Number(b.isDone) || b.timestampMs - a.timestampMs)
    );
    setReminderDone(smsId, done)
      .then(bump)
      .catch(bump);
  };

  const handlePurgeExpiredOtps = async (): Promise<number> => {
    const removed = await purgeExpiredOtps();
    bump();
    return removed;
  };

  const handleQuickReply = async (threadId: number, body: string, simSlot: 0 | 1) => {
    await queueOutgoing({ threadId, body, simSlot });
    bump();
  };

  /** Resolves true only when the code really reached the clipboard. */
  const handleCopyOtp = async (code: string): Promise<boolean> => {
    if (platform === 'pending') {
      setNotice('Snipt is still starting. Try again in a moment.');
      return false;
    }
    const native = await copySensitive(platform, code);
    if (native === 'ok') {
      setClipboardClearSecondsLeft(30);
      return true;
    }
    if (native === 'failed') {
      setNotice('Could not copy the code.');
      return false;
    }
    try {
      await navigator.clipboard.writeText(code);
    } catch {
      setNotice('Could not copy the code.');
      return false;
    }
    setNotice(
      'Code copied. This system cannot confirm the clipboard is still Snipt\'s, so it will not clear it automatically: clear it yourself after use.'
    );
    return true;
  };

  // Links from reminder cards open in the phone's browser through the native intent (a WebView link would load
  // inside the app or do nothing); other platforms use the browser's own opener.
  const handleOpenLink = (href: string) => {
    const opened = platform === 'android'
      ? openUrl(platform, href)
      : Promise.resolve(void window.open(href, '_blank', 'noopener,noreferrer'));
    opened.catch(() => setNotice('Could not open that link.'));
  };

  const handleMarkRead = (id: number) =>
    markRead(id)
      .then(bump)
      .catch((e: unknown) => {
        setNotice(e instanceof Error ? e.message : String(e));
        bump();
      });

  const companionAndroid = isAndroidCompanion(platform, caps.defaultSmsRole);
  const handleDeleteOne = (id: number) =>
    deleteMessages([id])
      .then((r) => {
        if (r.failedIds.length > 0)
          setNotice('Could not delete the message from the system SMS store; it is kept. Try again.');
        else if (r.deleted > 0 && companionAndroid)
          setNotice(companionDeleteNotice('Message deleted from Snipt.', platform, caps.defaultSmsRole));
        bump();
      })
      .catch(() => {
        setNotice('Could not confirm the message was deleted.');
        bump();
      });

  const handleApplyCleanup = async (buckets: CleanupBucketId[]): Promise<number> => {
    const removed = await applyCleanup(buckets);
    bump();
    return removed;
  };

  const handleChangeCycleDay = (method: PaymentMethod, day: number) => {
    const next = { ...cycleConfig, [method]: day };
    setCycleConfig(next);
    setCycle(next)
      .then(bump)
      .catch(() => {
        getSettings()
          .then((s) => setCycleConfig(s.cycleConfig))
          .catch(() => {});
      });
  };

  const budgetRef = useRef<BudgetPlannerSummary | null>(null);
  budgetRef.current = budget;
  const budgetTimer = useRef<number | undefined>(undefined);
  const handleChangeBudgetLimit = (category: BudgetCategoryId, limit: number) => {
    setBudgetState((prev) =>
      prev
        ? {
            ...prev,
            categories: prev.categories.map((c) =>
              c.category === category ? { ...c, limit } : c
            ),
          }
        : prev
    );
    window.clearTimeout(budgetTimer.current);
    budgetTimer.current = window.setTimeout(() => {
      const cats = budgetRef.current?.categories;
      if (!cats) return;
      const limits = Object.fromEntries(cats.map((c) => [c.category, c.limit])) as BudgetLimits;
      setBudget(limits)
        .then(bump)
        .catch(() => {});
    }, 350);
  };

  const handleChangeMonthlyBudget = (limit: number) => {
    if (!budget) return;
    const weighted = budget.totalBudget > 0 ? budget.categories : budget.categories.map((category) =>
      ({ ...category, limit: DEFAULT_BUDGET_LIMITS[category.category] }));
    const total = weighted.reduce((sum, category) => sum + category.limit, 0);
    let distributed = 0;
    let weight = 0;
    const limits = { ...DEFAULT_BUDGET_LIMITS };
    for (const category of weighted) {
      weight += category.limit;
      const cumulative = Math.round(limit * weight / total);
      limits[category.category] = cumulative - distributed;
      distributed = cumulative;
    }
    window.clearTimeout(budgetTimer.current);
    setBudget(limits).then(bump).catch(() => setNotice('Could not save the monthly budget.'));
  };

  const handleChangeBudgetPeriod = (next: BudgetPeriod) => {
    const prev = budgetPeriod;
    setBudgetPeriodState(next);
    setBudgetPeriod(next)
      .then((saved) => {
        setBudgetPeriodState(saved);
        bump();
      })
      .catch(() => {
        setBudgetPeriodState(prev);
        setNotice('Could not save the budget period.');
      });
  };

  const handleRestoreDefaultLimits = () => {
    window.clearTimeout(budgetTimer.current);
    setBudget({ ...DEFAULT_BUDGET_LIMITS })
      .then(bump)
      .catch(() => setNotice('Could not restore the default limits.'));
  };

  // Mirror Snipt-saved contacts to widget prefs immediately on start and when saved contacts change.
  useEffect(() => {
    if (platform !== 'android') return;
    void syncWidgetContacts(platform, savedContactsMirror(localContacts));
  }, [platform, localContacts]);

  // Home-screen widgets (Android): masked, OTP-free snapshot after data
  // changes, throttled. The budget is the current budget period.
  useEffect(() => {
    if (platform !== 'android') return;
    let cancelled = false;
    const id = window.setTimeout(() => {
      void (async () => {
        try {
          const epoch = await getWidgetEpoch(platform);
          if (cancelled) return;
          const [b, allPage, c, ...tabPages] = await Promise.all([
            fetchBudgetStats(true),
            threadsPage('All', 'all', null, 6),
            fetchInboxCounts(),
            ...WIDGET_TABS.map((tab) => threadsPage('All', 'all', null, 6, tab)),
          ]);
          if (cancelled) return;
          const tabThreads = Object.fromEntries(WIDGET_TABS.map((tab, i) => [tab, tabPages[i].threads]));
          await updateWidgets(
            platform,
            buildWidgetSnapshot({
              allThreads: allPage.threads,
              tabThreads,
              counts: c,
              budget: b,
              budgetPeriod,
              contacts,
              contactsGranted,
              previews: prefs.widgetPreviews,
              accent: paletteAccent(prefs.colorPalette, theme),
              now: Date.now(),
            }),
            epoch
          );
        } catch {
          // ignore transient widget update errors
        }
      })();
    }, 1200);
    return () => {
      cancelled = true;
      window.clearTimeout(id);
    };
  }, [platform, version, prefs.widgetPreviews, prefs.colorPalette, theme, contacts, contactsGranted, budgetPeriod]);

  const handleLoadSample = () => {
    setIsLoadingSample(true);
    devImportSeed()
      .then(bump)
      .catch(() => {})
      .finally(() => setIsLoadingSample(false));
  };

  // ---- contacts, stocks, personal finance & compose handlers ----------------
  const handleSaveContact = (input: { name: string; phone: string; label?: string }) => {
    setContacts((prev) => {
      const next = upsertContact(prev, input);
      saveContacts(next);
      return next;
    });
    if (platform === 'web' && !localContactsGranted) {
      setContactsGranted(true);
      saveContactsPermission(true);
    }
    setNotice(`Saved contact ${input.name}.`);
  };

  const handleToggleContactsGranted = () => {
    setContactsGranted((prev) => {
      const next = !prev;
      saveContactsPermission(next);
      return next;
    });
  };

  const handleSendNewMessage = async (payload: {
    address: string;
    contactName?: string;
    body: string;
    simSlot: 0 | 1;
  }) => {
    const signature = caps.defaultSmsRole && preferences['messaging.signature'].trim();
    const res = await queueOutgoing({
      address: payload.address,
      body: signature ? `${payload.body}\n${signature}` : payload.body,
      simSlot: payload.simSlot,
    });
    setActiveTab('inbox');
    setInboxFilter('All');
    setSearchQuery('');
    setSelectedThread(res.thread);
    bump();
    setNotice(`Queued SMS to ${payload.contactName || payload.address} via SIM ${payload.simSlot + 1}.`);
  };

  const handleAddStockTrade = (trade: StockTrade) => {
    void portfolio.change({ kind: 'saveTrade', trade });
    if (trade.price > 0 && trade.side !== 'DIVIDEND' && portfolio.data.stockLtp[trade.symbol] === undefined) {
      void portfolio.change({ kind: 'setPrice', symbol: trade.symbol, price: trade.price });
    }
    setNotice(`Recorded ${trade.side} for ${trade.symbol}.`);
  };

  // A trade the SMS parser created is hidden (ingest keeps it hidden); a trade the user typed is deleted.
  const handleDeleteStockTrade = (id: string) => {
    const trade = portfolio.data.stockTrades.find((row) => row.id === id);
    void portfolio.change(trade?.sourceSmsId != null
      ? { kind: 'hideTrade', id, hidden: true }
      : { kind: 'deleteTrade', id });
  };

  const handleUpdateStockLtp = (symbol: string, price: number) =>
    void portfolio.change({ kind: 'setPrice', symbol, price });

  const handleAddManualTransaction = (transaction: ManualTransaction) => {
    void portfolio.change({ kind: 'saveTransaction', transaction });
    setNotice(`Added ${transaction.direction === 'Credit' ? 'income' : 'expense'}: ${transaction.note}.`);
  };

  const handleDeleteManualTransaction = (id: string) => void portfolio.change({ kind: 'deleteTransaction', id });

  const handleSaveTxnOverride = (id: string, value: TransactionOverride) =>
    void portfolio.change({ kind: 'setOverride', id, value });

  const handleAddGoal = (goal: SavingsGoal) => {
    void portfolio.change({ kind: 'saveGoal', goal });
    setNotice(`Created savings goal "${goal.nickname}".`);
  };

  const handleUpdateGoalSaved = (id: string, savedAmount: number) => {
    const goal = portfolio.data.savingsGoals.find((row) => row.id === id);
    if (goal) void portfolio.change({ kind: 'saveGoal', goal: { ...goal, savedAmount } });
  };

  const handleDeleteGoal = (id: string) => void portfolio.change({ kind: 'deleteGoal', id });

  const handleChangeEpfBalance = (balance: number) => void portfolio.change({ kind: 'setEpf', balance });

  // Dev simulator: goes through the same ingest command as the Android receiver.
  const handleDeliverSimulatedSms = (payload: IncomingSms) => {
    ingestIncoming(payload)
      .then((r) => {
        setNowMs(Date.now());
        if (r.notification.notify) setLatestNotification(r.notification);
        setActiveTab('inbox');
        setInboxFilter('All');
        bump();
        setSelectedThread(r.thread);
      })
      .catch(() => {});
  };

  return (
    <LazyMotion features={domAnimation} strict>
      <MotionConfig reducedMotion="user">
        <div className="app-shell relative flex flex-col overflow-hidden bg-slate-50 text-slate-900 dark:bg-slate-950 dark:text-slate-100 glass:bg-transparent">
          {/* Luminous static ambient orbs driven by active color palette (0 FPS idle) */}
          {glassActive && (
            <div
              aria-hidden="true"
              className="ambient-canvas pointer-events-none fixed inset-0 -z-10 overflow-hidden transition-colors"
            >
              <div
                className="liquid-ambient-a absolute -top-28 -left-24 w-[58vw] h-[58vw] max-w-[780px] max-h-[780px] rounded-full opacity-90 dark:opacity-45 blur-3xl"
                style={{
                  background:
                    theme === 'dark' ? 'var(--snipt-orb-a-dark)' : 'var(--snipt-orb-a)',
                }}
              />
              <div
                className="liquid-ambient-b absolute -bottom-32 -right-24 w-[62vw] h-[62vw] max-w-[840px] max-h-[840px] rounded-full opacity-85 dark:opacity-40 blur-3xl"
                style={{
                  background:
                    theme === 'dark' ? 'var(--snipt-orb-b-dark)' : 'var(--snipt-orb-b)',
                }}
              />
            </div>
          )}

          <TopBar
            activeTab={activeTab}
            onSelectTab={navigate}
            onOpenNewMessage={caps.canSend && activeTab === 'inbox' ? () => setNewMessageOpen(true) : undefined}
            unreadCount={counts?.unread ?? 0}
            designStyle={glassActive ? 'glass' : 'solid'}
            onOpenSettings={() => openSettings(activeTab === 'inbox' ? 'Inbox & Messaging' : activeTab === 'reminders' ? 'Vault & Backup' : activeTab)}
            sim={simFilter}
            simSlots={caps.simSlots}
            onChangeSim={setSimFilter}
            selection={activeTab === 'inbox' && selection.rows.length > 0 && (
              <InboxSelectionBar count={selection.rows.length} all={selectedAll}
                close={() => selection.select([])}
                onToggleAll={() => selectedAll ? selection.select([]) : void selectAll()}
                disabled={(action) => !canInboxAct(action, selection.rows)}
                action={(action) => inboxAction(action, selection.rows)} />
            )}
          />

          <m.div
            key={activeTab}
            initial={{ opacity: 0, y: 5 }}
            animate={{ opacity: 1, y: 0 }}
            transition={{ duration: 0.16, ease: [0.16, 1, 0.3, 1] }}
            className="flex-1 flex min-h-0 overflow-hidden"
          >
            {activeTab === 'inbox' && inboxFilter === 'Vault' && (
              <ManualVault key={preferences['vault.lock']} platform={platform} defaultSmsRole={caps.defaultSmsRole} lock={preferences['vault.lock']} pending={vaultPending}
                onChanged={onVaultChanged} onMoving={onVaultMoving} onLocked={clearVaultPending}
                onSettings={() => openSettings('Vault & Backup')} onBack={() => changeInboxFilter('All')}
                onRequestRole={openDefaultSmsConfirm} onNotice={setNotice} />
            )}
            {activeTab === 'inbox' && (
              <div className={inboxFilter === 'Vault' ? 'hidden' : 'flex flex-1 min-w-0'}>
              <InboxView
                version={version}
                activeFilter={inboxFilter}
                onChangeFilter={changeInboxFilter}
                otpVisible={otpVisible}
                vaultVisible={vaultVisible}
                preferences={preferences}
                selectedRows={selection.rows}
                onRegisterAll={selection.register}
                onToggleSelected={toggleSelection}
                onSelectAll={() => void selectAll()}
                onAction={inboxAction}
                canAct={canInboxAct}
                pendingDeleteIds={pendingDeleteIds}
                replyFocus={replyFocus}
                companionReplyAvailable={!!android.status?.notificationListenerEnabled}
                companionKey={selectedThread ? android.replyKey(selectedThread.threadId) : undefined}
                pinned={inboxFilter === 'Vault' ? null : <PinnedReminders reminders={reminders}
                  enabled={preferences['reminders.showCards']} nowMs={nowMs}
                  onDone={handleToggleReminderDone} onOpen={handleJumpToThread} onAll={() => navigate('reminders')}
                  onOpenLink={handleOpenLink} />}
                simFilter={simFilter}
                onChangeSimFilter={setSimFilter}
                searchQuery={searchQuery}
                debouncedQuery={debouncedQuery}
                onChangeSearch={setSearchQuery}
                selectedThread={selectedThread}
                onSelectThread={(thread) => { setReplyFocus(0); setSelectedThread(thread); }}
                onThreadPatched={(patch) =>
                  setSelectedThread((prev) => (prev ? { ...prev, ...patch } : prev))
                }
                onChanged={bump}
                onNotice={setNotice}
                counts={counts}
                caps={caps}
                onCopyOtp={handleCopyOtp}
                completedReminderIds={completedReminderIds}
                onToggleReminderDone={handleToggleReminderDone}
                autoTranslateToEnglish={prefs.autoTranslateToEnglish}
                onLoadSample={import.meta.env.DEV ? handleLoadSample : undefined}
                isLoadingSample={isLoadingSample}
                onGoToBackup={() => setActiveTab('reminders')}
                nowMs={nowMs}
                textScale={textScale}
                operatingMode={prefs.operatingMode}
                contacts={contacts}
                contactsGranted={contactsGranted}
                onSaveContact={handleSaveContact}
                onOpenNewMessage={() => setNewMessageOpen(true)}
                onOpenSimulate={
                  import.meta.env.DEV && !DEV_SHOT?.get('shot')
                    ? () => setSimulateOpen(true)
                    : undefined
                }
              />
              </div>
            )}

            {(activeTab === 'finance' || activeTab === 'budget') &&
              (finance && budget ? (
                <FinanceView
                  version={version}
                  key={activeTab === 'finance' ? financeSection : 'budget'}
                  page={activeTab}
                  initialFinanceTab={financeSection}
                  onOpenSettings={() => openSettings(activeTab)}
                  onChangeMonthlyBudget={handleChangeMonthlyBudget}
                  historySummary={financeHistory ?? finance}
                  summary={finance}
                  budgetStats={budget}
                  cycleConfig={cycleConfig}
                  onChangeCycleDay={handleChangeCycleDay}
                  onlyActiveCycle={onlyActiveCycle}
                  onToggleOnlyActiveCycle={setOnlyActiveCycle}
                  onChangeBudgetLimit={handleChangeBudgetLimit}
                  onOpenThread={handleJumpToThread}
                  nowMs={nowMs}
                  budgetPeriod={budgetPeriod}
                  onChangeBudgetPeriod={handleChangeBudgetPeriod}
                  onRestoreDefaultLimits={handleRestoreDefaultLimits}
                  manualTransactions={manualTransactions}
                  onAddManualTransaction={handleAddManualTransaction}
                  onDeleteManualTransaction={handleDeleteManualTransaction}
                  txnOverrides={txnOverrides}
                  onSaveTxnOverride={handleSaveTxnOverride}
                  goals={savingsGoals}
                  onAddGoal={handleAddGoal}
                  onUpdateGoalSaved={handleUpdateGoalSaved}
                  onDeleteGoal={handleDeleteGoal}
                  epfBalance={epfBalance}
                  onChangeEpfBalance={handleChangeEpfBalance}
                />
              ) : (
                <main className="flex-1 flex items-center justify-center text-sm text-slate-500 dark:text-slate-400">
                  Loading finance...
                </main>
              ))}

            {activeTab === 'stocks' && (
              <StocksView
                trades={stockTrades}
                ltpMap={stockLtpMap}
                onAddTrade={handleAddStockTrade}
                onDeleteTrade={handleDeleteStockTrade}
                onUpdateLtp={handleUpdateStockLtp}
              />
            )}

            {activeTab === 'reminders' && (
              <RemindersView
                preferredCloudProvider={prefs.preferredCloudProvider}
                onChangeCloudProvider={(p) => patchPrefs({ preferredCloudProvider: p })}
                lastBackupAtMs={prefs.lastBackupAtMs}
                onBackupSuccess={(t) => patchPrefs({ lastBackupAtMs: t })}
                onRestored={() => {
                  setSelectedThread(null);
                  getSettings()
                    .then((s) => setCycleConfig(s.cycleConfig))
                    .catch(() => {});
                  bump();
                }}
                readOnly={caps.readOnly}
                nativePicker={platform === 'pending' ? null : caps.nativePicker}
                onImportMissing={
                  platform === 'android'
                    ? async () => {
                        const n = await importMissing(platform);
                        bump();
                        return n;
                      }
                    : undefined
                }
                onOpenVault={
                  platform === 'android'
                    ? () => {
                        setSelectedThread(null);
                        setInboxFilter('Vault');
                        setActiveTab('inbox');
                      }
                    : undefined
                }
                otps={otps}
                reminders={reminders}
                remindersLoading={remindersLoading}
                weeklyScan={scan}
                scanScheduleDay={prefs.scanScheduleDay}
                onChangeScanScheduleDay={(d) => patchPrefs({ scanScheduleDay: d })}
                onApplyCleanup={handleApplyCleanup}
                onPurgeExpiredOtps={handlePurgeExpiredOtps}
                onCopyOtp={handleCopyOtp}
                clipboardClearSecondsLeft={clipboardClearSecondsLeft}
                revealEnabled={vaultSecure}
                onToggleReminderDone={handleToggleReminderDone}
                onOpenThread={handleJumpToThread}
                nowMs={nowMs}
              />
            )}
          </m.div>
          <BottomNav activeTab={settingsOpen ? 'settings' : activeTab} onSelectTab={navigate} showStocks={showStocks} unreadCount={counts?.unread ?? 0} />

          {import.meta.env.DEV && SimulateSmsModal && simulateOpen && (
            <Suspense fallback={null}>
              <SimulateSmsModal
                isOpen={simulateOpen}
                onClose={() => setSimulateOpen(false)}
                onDeliver={handleDeliverSimulatedSms}
              />
            </Suspense>
          )}

          {newMessageOpen && caps.canSend && <NewMessageModal
            isOpen
            initialBody={forwardText}
            preferences={preferences}
            onClose={() => { setNewMessageOpen(false); setForwardText(''); }}
            contacts={contacts}
            contactsGranted={platform === 'android' ? phoneContactsGranted || contacts.length > 0 : contactsGranted}
            onGrantContacts={() => {
              if (platform === 'android') { void grantPermissions(['contacts']); return; }
              setContactsGranted(true);
              saveContactsPermission(true);
            }}
            onSaveContact={handleSaveContact}
            onSend={handleSendNewMessage}
            simSlots={caps.simSlots}
            companionMode={prefs.operatingMode === 'companion'}
          />}

          <NotificationBanner
            notification={latestNotification}
            onDismiss={() => setLatestNotification(null)}
            onOpenThread={handleJumpToThread}
            onCopyOtp={handleCopyOtp}
            onMarkRead={handleMarkRead}
            onDeleteSms={handleDeleteOne}
            onQuickReply={caps.canSend ? handleQuickReply : undefined}
          />

          {capsError && (
            <div
              role="alert"
              className="fixed top-[calc(var(--inset-top,0px)+3.5rem)] left-4 right-4 md:left-auto md:right-6 md:w-96 z-40 px-4 py-3 text-xs rounded-xl border border-red-200 dark:border-red-900 bg-white dark:bg-slate-900 text-slate-800 dark:text-slate-100 shadow-lg"
            >
              <p className="font-semibold">Snipt could not finish starting</p>
              <p className="mt-1 text-slate-600 dark:text-slate-300">
                The code vault and backup stay locked until it does.
              </p>
              <button
                type="button"
                onClick={() => {
                  capsAttempt.current = 0;
                  setCapsError(false);
                  refreshCaps();
                }}
                className="mt-2 px-3 py-1.5 rounded-lg bg-slate-900 text-white dark:bg-white dark:text-slate-900 font-semibold"
              >
                Retry
              </button>
            </div>
          )}

          {settingsOpen && (
            <SettingsSheet
              initialGroup={settingsGroup}
              platform={platform}
              nativeStatus={android.status}
              preferences={preferences}
              setPreference={setPreference}
              nativePrefsSupported={nativePrefsSupported}
              onGrant={grantPermissions}
              onOpenAndroidSettings={openAndroidSettings}
              onOpenVault={() => { setSettingsOpen(false); setSelectedThread(null); setInboxFilter('Vault'); setActiveTab('inbox'); }}
              onOpenBackup={() => { setSettingsOpen(false); navigate('reminders'); }}
              onOpenBudget={() => { setSettingsOpen(false); navigate('budget'); }}
              onClose={() => setSettingsOpen(false)}
              themeMode={themeMode}
              onChangeThemeMode={setThemeMode}
              resolvedTheme={theme}
              colorPalette={prefs.colorPalette}
              onChangeColorPalette={(p) => patchPrefs({ colorPalette: p })}
              pureBlack={prefs.pureBlack}
              onTogglePureBlack={() => patchPrefs({ pureBlack: !prefs.pureBlack })}
              designStyle={designStyle}
              glassActive={glassActive}
              onChangeDesignStyle={(s) => {
                setDesignStyle(s);
                if (s === 'glass') setDegraded(!glassSupported() || prefersReducedTransparency());
              }}
              autoTranslate={prefs.autoTranslateToEnglish}
              onToggleAutoTranslate={() =>
                patchPrefs({ autoTranslateToEnglish: !prefs.autoTranslateToEnglish })
              }
              operatingMode={prefs.operatingMode}
              onChangeOperatingMode={handleChangeOperatingMode}
              contactsGranted={localContactsGranted}
              onToggleContactsGranted={handleToggleContactsGranted}
              secureScreen={platform === 'android' ? prefs.secureScreen : undefined}
              onToggleSecureScreen={() => patchPrefs({ secureScreen: !prefs.secureScreen })}
              widgetPreviews={platform === 'android' ? prefs.widgetPreviews : undefined}
              onToggleWidgetPreviews={() => patchPrefs({ widgetPreviews: !prefs.widgetPreviews })}
              defaultSmsRole={platform === 'android' ? caps.defaultSmsRole : undefined}
              onRequestRole={openDefaultSmsConfirm}
              update={platform === 'android' || platform === 'linux' ? update : undefined}
              onOpenFinance={(section) => {
                setFinanceSection(section);
                setSettingsOpen(false);
                setSelectedThread(null);
                setActiveTab('finance');
              }}
            />
          )}

          {update.offerOpen && !settingsOpen && <UpdateOffer update={update} />}

          {confirmDefaultModal && (
            <ConfirmDefaultSmsModal
              platform={platform}
              onCancel={() => setConfirmDefaultModal(false)}
              onOpenNotifications={() => void openAndroidSettings('open_app_notification_settings', { package: 'com.google.android.apps.messaging' })}
              onConfirm={handleConfirmDefaultSms}
            />
          )}

          {draft && (
            <DraftSheet
              draft={draft}
              canSend={caps.canSend}
              onCancel={() => setDraft(null)}
              onSend={async (address, body) => {
                await queueOutgoing({ address, body, simSlot: 0 });
                setDraft(null);
                bump();
              }}
            />
          )}

          <FloatingStatusStack
            deleteCount={inboxDelete.pending.length}
            companionAndroid={companionAndroid}
            onUndo={inboxDelete.undo}
            notice={notice}
          />
        </div>
      </MotionConfig>
    </LazyMotion>
  );
}

function DraftSheet({
  draft,
  canSend,
  onCancel,
  onSend,
}: {
  draft: ComposeDraft;
  canSend: boolean;
  onCancel: () => void;
  onSend: (address: string, body: string) => Promise<void>;
}) {
  const [address, setAddress] = useState(draft.address);
  const [body, setBody] = useState(draft.body);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useBackLayer(true, onCancel);
  const ready = canSend && address.trim() !== '' && body.trim() !== '' && !busy;
  return (
    <div
      role="dialog"
      aria-label="New message"
      className="fixed inset-x-4 bottom-[calc(var(--inset-bottom,0px)+1rem)] md:left-auto md:right-6 md:w-96 z-50 p-4 rounded-2xl border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 text-slate-800 dark:text-slate-100 shadow-xl text-sm"
    >
      <p className="font-semibold mb-2">New message</p>
      <input
        aria-label="To"
        value={address}
        onChange={(e) => setAddress(e.target.value)}
        maxLength={128}
        inputMode="tel"
        placeholder="To"
        className="w-full mb-2 px-3 py-2 rounded-lg border border-slate-200 dark:border-slate-700 bg-transparent"
      />
      <textarea
        aria-label="Message"
        value={body}
        onChange={(e) => setBody(e.target.value)}
        rows={3}
        placeholder="Message"
        className="w-full px-3 py-2 rounded-lg border border-slate-200 dark:border-slate-700 bg-transparent"
      />
      {error && <p className="mt-1 text-xs text-red-600">{error}</p>}
      <div className="mt-2 flex justify-end gap-2">
        <button type="button" onClick={onCancel} className="px-3 py-1.5 rounded-lg">
          Cancel
        </button>
        <button
          type="button"
          disabled={!ready}
          onClick={() => {
            setBusy(true);
            onSend(address.trim(), body).catch(() => {
              setError('Could not send this message.');
              setBusy(false);
            });
          }}
          className="px-3 py-1.5 rounded-lg bg-slate-900 text-white dark:bg-white dark:text-slate-900 font-semibold disabled:opacity-40"
        >
          Send
        </button>
      </div>
    </div>
  );
}
