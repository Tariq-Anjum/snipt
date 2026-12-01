import { invoke } from '@tauri-apps/api/core';

export class AmbiguousTradeSourceError extends Error {
  constructor(
    message: string,
    readonly count: number,
    readonly day: string,
    readonly ordinary = 0,
    readonly vaulted = 0,
  ) {
    super(message);
    this.name = 'AmbiguousTradeSourceError';
  }
}

/** True inside the Tauri webview (Linux window / Android WebView). */
export function isTauri(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

/**
 * Single IPC choke point. Tauri converts camelCase JS argument keys to the
 * snake_case Rust parameter names, so callers pass flat camelCase objects.
 * Outside Tauri, only `vite dev` gets the in-page engine fallback; the
 * production bundle statically drops that branch (`import.meta.env.DEV`).
 */
export async function call<T>(
  cmd: string,
  args?: Record<string, unknown>
): Promise<T> {
  if (isTauri()) {
    try {
      return await invoke<T>(cmd, args);
    } catch (e) {
      if (e && typeof e === 'object' && 'code' in e && (e as { code?: unknown }).code === 'ambiguousTradeSource') {
        const err = e as { message?: string; count?: number; day?: string; ordinary?: number; vaulted?: number };
        throw new AmbiguousTradeSourceError(
          err.message ?? 'command failed',
          typeof err.count === 'number' ? err.count : 0,
          typeof err.day === 'string' ? err.day : '',
          typeof err.ordinary === 'number' ? err.ordinary : 0,
          typeof err.vaulted === 'number' ? err.vaulted : 0,
        );
      }
      throw new Error(typeof e === 'string' ? e : (e as Error)?.message ?? 'command failed');
    }
  }
  if (import.meta.env.DEV) {
    const m = await import('./devFallback');
    return (await m.dispatch(cmd, args ?? {})) as T;
  }
  throw new Error('Snipt core is unavailable outside the Tauri runtime.');
}
