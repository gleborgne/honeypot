// Whether the PC answers, and whether it still knows this phone.

import { onHttp, setDeviceKey } from '../api/http';
import { Store } from './store';

export interface Connection {
  online: boolean;
  /** When the PC last answered. */
  lastSeen: number | null;
}

export type Pairing = 'unknown' | 'paired' | 'unpaired' | 'revoked';

export const connection = new Store<Connection>({ online: true, lastSeen: null });
export const pairing = new Store<Pairing>('unknown');

/** Remembered so that a phone that was paired is told it lost access, not asked to pair anew. */
const PAIRED = 'hp.paired';

export function wasPaired(): boolean {
  return localStorage.getItem(PAIRED) === '1';
}

export function markPaired(): void {
  localStorage.setItem(PAIRED, '1');
  pairing.set('paired');
}

export function markForgotten(): void {
  localStorage.removeItem(PAIRED);
  setDeviceKey(null);
  pairing.set('unpaired');
}

export function markUnpaired(): void {
  if (pairing.get() === 'revoked') return;
  pairing.set(wasPaired() ? 'revoked' : 'unpaired');
  localStorage.removeItem(PAIRED);
  setDeviceKey(null);
}

/** Changes each time something was sent and its answer lost. */
export const doubts = new Store(0);

onHttp({
  reached: () => connection.set({ online: true, lastSeen: Date.now() }),
  unreachable: () => {
    const now = connection.get();
    if (now.online) connection.set({ ...now, online: false });
  },
  doubt: () => doubts.set(doubts.get() + 1),
  unpaired: markUnpaired,
});
