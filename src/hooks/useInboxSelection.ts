import { useCallback, useEffect, useState } from 'react';
import type { ThreadRow } from '../api';

export type LoadAll = () => Promise<{ rows: ThreadRow[]; truncated: boolean }>;

export function useInboxSelection(scope: string) {
  const [state, setState] = useState<{ scope: string; rows: ThreadRow[] }>({ scope, rows: [] });
  const rows = state.scope === scope ? state.rows : [];
  const [allSource, setAllSource] = useState<{ scope: string; load: LoadAll }>();
  useEffect(() => {
    if (state.scope !== scope) setState({ scope, rows: [] });
  }, [scope, state.scope]);
  const select = useCallback((rows: ThreadRow[]) => setState({ scope, rows }), [scope]);
  const register = useCallback((load: LoadAll) => setAllSource({ scope, load }), [scope]);
  return { rows, select, register, loadAll: allSource?.scope === scope ? allSource.load : undefined };
}
