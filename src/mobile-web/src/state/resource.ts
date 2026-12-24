// What a screen reads from the PC. The last answer is kept in memory only, and stays on screen
// when the PC stops answering — but it is then not `fresh`: nothing is answered from it.

import { useCallback, useEffect, useRef, useState } from 'react';
import { ApiError, Unreachable } from '../api/http';
import { connection } from './connection';
import { Store, useStore } from './store';

const cache = new Map<string, unknown>();
const readers = new Set<() => void>();
/** Changes each time what was read can no longer be trusted. */
const epoch = new Store(0);

/** Reads again everything on screen. */
export function refresh(): void {
  for (const reader of readers) reader();
}

/** The page was away, or the connection was cut: what is on screen may be answered already. */
export function invalidate(): void {
  epoch.set(epoch.get() + 1);
  refresh();
}

let wasOnline = connection.get().online;
connection.subscribe(() => {
  const { online } = connection.get();
  if (online === wasOnline) return;
  wasOnline = online;
  if (online) refresh();
  else epoch.set(epoch.get() + 1);
});

export function forgetData(): void {
  cache.clear();
}

export interface Resource<T> {
  data: T | undefined;
  error: Error | null;
  loading: boolean;
  /** `data` was read since the last cut, and the last read did not fail. */
  fresh: boolean;
  reload(): void;
}

interface State {
  key: string;
  error: Error | null;
  loading: boolean;
  /** The epoch in which the read that succeeded started. */
  readAt: number | null;
}

export function useResource<T>(key: string, load: () => Promise<T>): Resource<T> {
  const [state, setState] = useState<State>({ key, error: null, loading: true, readAt: null });
  const [, setVersion] = useState(0);
  const loader = useRef(load);
  loader.current = load;
  const reader = useRef<() => void>(() => {});
  const now = useStore(epoch);

  useEffect(() => {
    let gone = false;
    // One read at a time: what is asked meanwhile makes one more read, after this one. So a busy
    // PC cannot keep every answer out of date.
    let reading = false;
    let again = false;
    const read = () => {
      if (reading) {
        again = true;
        return;
      }
      reading = true;
      const started = epoch.get();
      const settle = (next: State) => {
        setState(next);
        reading = false;
        if (!again) return;
        again = false;
        read();
      };
      loader.current().then(
        (data) => {
          if (gone) return;
          cache.set(key, data);
          setVersion((version) => version + 1);
          settle({ key, error: null, loading: false, readAt: started });
        },
        (error: Error) => {
          if (gone) return;
          if (!(error instanceof Unreachable) && !(error instanceof ApiError)) console.error(error);
          settle({ key, error, loading: false, readAt: null });
        },
      );
    };
    reader.current = read;
    setState({ key, error: null, loading: true, readAt: null });
    read();
    readers.add(read);
    return () => {
      readers.delete(read);
      gone = true;
    };
  }, [key]);

  const reload = useCallback(() => reader.current(), []);
  const current: State = state.key === key ? state : { key, error: null, loading: true, readAt: null };
  return {
    data: cache.get(key) as T | undefined,
    error: current.error,
    loading: current.loading,
    fresh: current.error === null && current.readAt === now,
    reload,
  };
}
