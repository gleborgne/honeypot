// What a screen reads from the PC. The last answer is kept in memory only, and stays on screen
// when the PC stops answering — but it is then not `fresh`: nothing is answered from it.

import { useCallback, useEffect, useRef, useState } from 'react';
import { ApiError, Busy, patience, Unreachable } from '../api/http';
import { connection, doubts } from './connection';
import { Store, useStore } from './store';

const cache = new Map<string, unknown>();
interface Reader {
  read(): void;
  /** Was read, or is being read, since the last cut. */
  fresh(): boolean;
}
const readers = new Set<Reader>();
/** Changes each time what was read can no longer be trusted. */
const epoch = new Store(0);

/** Reads again everything on screen. */
export function refresh(): void {
  for (const reader of readers) reader.read();
}

/** The page was away, or the connection was cut: what is on screen may be answered already. */
export function expire(): void {
  epoch.set(epoch.get() + 1);
}

export function invalidate(): void {
  expire();
  refresh();
}

doubts.subscribe(invalidate);

let wasOnline = connection.get().online;
connection.subscribe(() => {
  const { online } = connection.get();
  if (online === wasOnline) return;
  wasOnline = online;
  if (!online) {
    epoch.set(epoch.get() + 1);
    return;
  }
  // Not what was just read: it is that very answer which says that the PC is back.
  for (const reader of readers) if (!reader.fresh()) reader.read();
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

/** `keep` false: forgotten once nothing shows it, for keys that never come back. */
export function useResource<T>(key: string, load: () => Promise<T>, keep = true): Resource<T> {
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
    let started = 0;
    let readAt: number | null = null;
    let later: ReturnType<typeof setTimeout> | undefined;
    const read = () => {
      if (document.visibilityState === 'hidden') return;
      clearTimeout(later);
      if (reading) {
        again = true;
        return;
      }
      reading = true;
      started = epoch.get();
      const settle = (next: State) => {
        readAt = next.readAt;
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
          const lost = error instanceof Unreachable || error instanceof Busy;
          if (!lost && !(error instanceof ApiError)) console.error(error);
          if (lost) later = setTimeout(read, patience.again);
          settle({ key, error, loading: false, readAt: null });
        },
      );
    };
    reader.current = read;
    setState({ key, error: null, loading: true, readAt: null });
    read();
    const self: Reader = { read, fresh: () => (reading ? started : readAt) === epoch.get() };
    readers.add(self);
    return () => {
      readers.delete(self);
      clearTimeout(later);
      gone = true;
      if (!keep) cache.delete(key);
    };
  }, [key, keep]);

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
