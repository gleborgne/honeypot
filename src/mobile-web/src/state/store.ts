import { useLayoutEffect, useReducer } from 'react';

/** A value several components follow. */
export class Store<T> {
  private listeners = new Set<() => void>();

  constructor(private value: T) {}

  get = (): T => this.value;

  set(next: T): void {
    if (Object.is(next, this.value)) return;
    this.value = next;
    for (const listener of this.listeners) listener();
  }

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };
}

/**
 * Follows the store from the moment the screen is there. `useSyncExternalStore` starts a little
 * later: what is typed in between would be in the field, and unknown to the buttons.
 */
export function useStore<T>(store: Store<T>): T {
  const [, draw] = useReducer((count: number) => count + 1, 0);
  const value = store.get();
  useLayoutEffect(() => {
    if (!Object.is(store.get(), value)) draw();
    return store.subscribe(draw);
    // `value` is the one of the draw that just ended, and only that one can have been missed.
  }, [store]);
  return value;
}
