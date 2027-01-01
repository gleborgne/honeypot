// What a screen reads from the PC. The last answer is kept in memory only, and stays on screen
// when the PC stops answering — but it is then not `fresh`: nothing is answered from it.

import { useCallback, useEffect, useRef, useState } from 'react';
import { ApiError, Busy, forgetViews, patience, pcAnswers, Unreachable } from '../api/http';
import { connection, doubts } from './connection';
import { Store, useStore } from './store';

const cache = new Map<string, unknown>();
interface Reader {
  read(): void;
  /** Something changed on the PC: `read`, or a bit later for what is slow to work out. */
  changed(): void;
  /** Was read, or is being read, since the last cut. */
  fresh(): boolean;
}
const readers = new Set<Reader>();
/** Changes each time what was read can no longer be trusted. */
const epoch = new Store(0);

/** What was last read under this key, without reading it: for what a screen shows while it waits. */
export function lastRead<T>(key: string): T | undefined {
  return cache.get(key) as T | undefined;
}

/** Reads again everything on screen. */
export function refresh(): void {
  for (const reader of readers) reader.read();
}

/** The PC says that something changed. */
export function changed(): void {
  for (const reader of readers) reader.changed();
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

// While the entire PC is unreachable use one small probe for all mounted
// readers. A successful response wakes them through the connection store.
let retry: ReturnType<typeof setTimeout> | undefined;
let failures = 0;
function cancelProbe(): void {
  clearTimeout(retry);
  retry = undefined;
  failures = 0;
}

function probeLater(): void {
  if (retry !== undefined || connection.get().online || !readers.size) return;
  const delay = Math.min(30_000, patience.again * 2 ** failures);
  retry = setTimeout(async () => {
    retry = undefined;
    if (document.visibilityState === 'hidden' || !readers.size || connection.get().online) return;
    if (!(await pcAnswers())) {
      failures += 1;
      probeLater();
    }
  }, delay);
}

let wasOnline = connection.get().online;
connection.subscribe(() => {
  const { online } = connection.get();
  if (online === wasOnline) return;
  wasOnline = online;
  if (!online) {
    epoch.set(epoch.get() + 1);
    return;
  }
  cancelProbe();
  // Not what was just read: it is that very answer which says that the PC is back.
  for (const reader of readers) if (!reader.fresh()) reader.read();
});

export function forgetData(): void {
  cache.clear();
  forgetViews();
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

/** What Git says: the PC starts programs to know it. Not at each word of an agent. */
export const GIT_APART_MS = 5000;

/**
 * `keep` false: forgotten once nothing shows it, for keys that never come back. `apart`: the least
 * time between two reads, when it is the PC that says that something changed.
 */
export function useResource<T>(key: string, load: () => Promise<T>, keep = true, enabled = true, apart = 0): Resource<T> {
  const [state, setState] = useState<State>({ key, error: null, loading: true, readAt: null });
  const [, setVersion] = useState(0);
  const loader = useRef(load);
  loader.current = load;
  const reader = useRef<() => void>(() => {});
  const now = useStore(epoch);

  useEffect(() => {
    if (!enabled) return;
    let gone = false;
    // One read at a time: what is asked meanwhile makes one more read, after this one. So a busy
    // PC cannot keep every answer out of date.
    let reading = false;
    let again = false;
    let started = 0;
    let readAt: number | null = null;
    let later: ReturnType<typeof setTimeout> | undefined;
    let rests: ReturnType<typeof setTimeout> | undefined;
    let last = 0;
    const read = () => {
      if (document.visibilityState === 'hidden') return;
      clearTimeout(later);
      clearTimeout(rests);
      rests = undefined;
      last = Date.now();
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
          if (lost) {
            if (connection.get().online) later = setTimeout(read, patience.again);
            else probeLater();
          }
          settle({ key, error, loading: false, readAt: null });
        },
      );
    };
    reader.current = read;
    setState({ key, error: null, loading: true, readAt: null });
    read();
    const changed = () => {
      const rest = last + apart - Date.now();
      if (rest <= 0) read();
      else rests ??= setTimeout(read, rest);
    };
    const self: Reader = { read, changed, fresh: () => (reading ? started : readAt) === epoch.get() };
    readers.add(self);
    return () => {
      readers.delete(self);
      if (!readers.size) cancelProbe();
      clearTimeout(later);
      clearTimeout(rests);
      gone = true;
      if (!keep) cache.delete(key);
    };
  }, [key, keep, enabled, apart]);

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
