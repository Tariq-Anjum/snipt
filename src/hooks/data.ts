import { tabPage, tabSearch, type InboxTab } from '../api/inboxTabs';
import { useCallback, useEffect, useRef, useState } from 'react';
import {
  messagesPage,
  translateText,
  type InboxFilter,
  type MessageCursor,
  type MessageView,
  type SimFilter,
  type ThreadCursor,
  type ThreadRow,
  type TranslationResult,
} from '../api';

const EMPTY_THREADS: ThreadRow[] = [];
const clamp = (n: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, n));

/** Keyset-paged thread list. `version` bumps refetch in place (same depth). */
export function useThreadList(
  filter: InboxFilter,
  sim: SimFilter,
  query: string,
  version: number,
  tab?: InboxTab,
  enabled = true
) {
  const [threads, setThreads] = useState<ThreadRow[]>([]);
  const [loadedKey, setLoadedKey] = useState('');
  const [next, setNext] = useState<ThreadCursor | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const req = useRef(0);
  const lenRef = useRef(0);
  const keyRef = useRef('');
  const moreBusy = useRef(false);
  const q = query.trim();
  const key = `${filter}|${tab}|${sim}|${q}`;

  useEffect(() => {
    if (!enabled) return;
    setError(null);
    const sameView = keyRef.current === key;
    keyRef.current = key;
    const id = ++req.current;
    const limit = sameView ? clamp(lenRef.current, 50, 500) : 50;
    setLoading(true);
    const p = q
      ? tabSearch(filter, sim, q, 100, tab).then((rows) => ({ threads: rows, next: null }))
      : tabPage(filter, sim, null, limit, tab);
    p.then((page) => {
      if (id !== req.current) return;
      setLoadedKey(key);
      lenRef.current = page.threads.length;
      setThreads(page.threads);
      setNext(page.next);
      setError(null);
    })
      .catch((e: Error) => id === req.current && setError(e.message))
      .finally(() => id === req.current && setLoading(false));
    return () => { req.current += 1; };
  }, [filter, sim, q, version, tab, enabled, key]);

  const loadMore = useCallback(() => {
    if (loadedKey !== key || !enabled || !next || moreBusy.current || q) return;
    moreBusy.current = true;
    const id = req.current;
    tabPage(filter, sim, next, 50, tab)
      .then((page) => {
        if (id !== req.current) return;
        setThreads((prev) => {
          const seen = new Set(prev.map((t) => t.threadId));
          const merged = [...prev, ...page.threads.filter((t) => !seen.has(t.threadId))];
          lenRef.current = merged.length;
          return merged;
        });
        setNext(page.next);
      })
      .catch((e: Error) => setError(e.message))
      .finally(() => {
        moreBusy.current = false;
      });
  }, [next, filter, sim, q, tab, loadedKey, key, enabled]);

  return { threads: loadedKey === key ? threads : EMPTY_THREADS, hasMore: loadedKey === key && next !== null, loading, error, loadMore };
}

/** Messages of one thread, ascending (oldest first) for chat display. */
export function useThreadMessages(threadId: number | null, version: number) {
  const [messages, setMessages] = useState<MessageView[]>([]);
  const [next, setNext] = useState<MessageCursor | null>(null);
  const [loading, setLoading] = useState(false);
  const [openedAt, setOpenedAt] = useState(0);
  const req = useRef(0);
  const lenRef = useRef(0);
  const tidRef = useRef<number | null>(null);
  const olderBusy = useRef(false);
  const prepended = useRef(0);

  useEffect(() => {
    const same = tidRef.current === threadId;
    tidRef.current = threadId;
    const id = ++req.current;
    if (threadId === null) {
      setMessages([]);
      setNext(null);
      lenRef.current = 0;
      return;
    }
    if (!same) {
      setMessages([]);
      setNext(null);
      lenRef.current = 0;
    }
    setLoading(true);
    messagesPage(threadId, null, same ? clamp(lenRef.current, 50, 500) : 50)
      .then((page) => {
        if (id !== req.current) return;
        const asc = [...page.messages].reverse();
        lenRef.current = asc.length;
        setMessages(asc);
        setNext(page.next);
        if (!same) setOpenedAt((n) => n + 1);
      })
      .catch(() => {})
      .finally(() => id === req.current && setLoading(false));
  }, [threadId, version]);

  const loadOlder = useCallback(() => {
    if (threadId === null || !next || olderBusy.current) return;
    olderBusy.current = true;
    const id = req.current;
    messagesPage(threadId, next, 50)
      .then((page) => {
        if (id !== req.current) return;
        const older = [...page.messages].reverse();
        prepended.current = older.length;
        setMessages((prev) => {
          const merged = [...older, ...prev];
          lenRef.current = merged.length;
          return merged;
        });
        setNext(page.next);
      })
      .catch(() => {})
      .finally(() => {
        olderBusy.current = false;
      });
  }, [threadId, next]);

  const patch = useCallback((smsId: number, fn: (m: MessageView) => MessageView | null) => {
    setMessages((prev) =>
      prev.flatMap((m) => {
        if (m.sms.id !== smsId) return [m];
        const r = fn(m);
        return r ? [r] : [];
      })
    );
  }, []);

  /** Show a message the core just stored (e.g. a queued reply) at the bottom. */
  const append = useCallback((m: MessageView) => {
    setMessages((prev) => {
      if (prev.some((x) => x.sms.id === m.sms.id)) return prev;
      const merged = [...prev, m];
      lenRef.current = merged.length;
      return merged;
    });
    setOpenedAt((n) => n + 1);
  }, []);

  return {
    messages,
    hasOlder: next !== null,
    loading,
    loadOlder,
    patch,
    append,
    openedAt,
    prepended,
  };
}

export function useTranslation(text: string | null): TranslationResult | null {
  const [t, setT] = useState<TranslationResult | null>(null);
  useEffect(() => {
    let live = true;
    setT(null);
    if (text) {
      translateText(text)
        .then((r) => live && setT(r))
        .catch(() => {});
    }
    return () => {
      live = false;
    };
  }, [text]);
  return t;
}

export function useDebounced<T>(value: T, ms: number): T {
  const [v, setV] = useState(value);
  useEffect(() => {
    const id = window.setTimeout(() => setV(value), ms);
    return () => window.clearTimeout(id);
  }, [value, ms]);
  return v;
}
