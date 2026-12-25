// The remarks of a review ticked and unticked by hand, kept while the reader goes to the code and
// comes back. Never sent before a button says what they become.

import { Store } from './store';

/** By remark: only those whose box was moved. */
export type Ticks = Readonly<Record<number, boolean>>;

const NONE: Ticks = {};
const ticks = new Map<string, Store<Ticks>>();

/** Another review starts with its own ticks. */
export function ticksOf(review: string): Store<Ticks> {
  let store = ticks.get(review);
  if (!store) {
    store = new Store<Ticks>(NONE);
    ticks.set(review, store);
  }
  return store;
}

export function forgetTicks(): void {
  ticks.clear();
}
