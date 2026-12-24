// What a screen reads from the PC. The last answer is kept in memory only, and stays on screen
// when the PC stops answering.

import { useCallback, useEffect, useRef, useState } from 'react';
import { ApiError, Unreachable } from '../api/http';

const cache = new Map<string, unknown>();
const readers = new Set<() => void>();

/** Reads again everything on screen. */
export function refresh(): void {
  for (const reader of readers) reader();
}

export function forgetData(): void {
  cache.clear();
}

export function cached<T>(key: string): T | undefined {
  return cache.get(key) as T | undefined;
}

export interface Resource<T> {
  data: T | undefined;
  error: Error | null;
  loading: boolean;
  reload(): void;
}

export function useResource<T>(key: string, load: () => Promise<T>): Resource<T> {
  const [state, setState] = useState<{ key: string; error: Error | null; loading: boolean }>({
    key,
    error: null,
    loading: true,
  });
  const [, setVersion] = useState(0);
  const loader = useRef(load);
  loader.current = load;
  const turn = useRef(0);

  const reload = useCallback(() => {
    const mine = ++turn.current;
    loader.current().then(
      (data) => {
        if (mine !== turn.current) return;
        cache.set(key, data);
        setVersion((version) => version + 1);
        setState({ key, error: null, loading: false });
      },
      (error: Error) => {
        if (mine !== turn.current) return;
        if (!(error instanceof Unreachable) && !(error instanceof ApiError)) console.error(error);
        setState({ key, error, loading: false });
      },
    );
  }, [key]);

  useEffect(() => {
    setState({ key, error: null, loading: true });
    reload();
    readers.add(reload);
    return () => {
      readers.delete(reload);
      turn.current += 1;
    };
  }, [key, reload]);

  const current = state.key === key ? state : { key, error: null, loading: true };
  return { data: cached<T>(key), error: current.error, loading: current.loading, reload };
}
