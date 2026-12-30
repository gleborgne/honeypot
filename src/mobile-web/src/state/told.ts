// What was just done, said at the bottom of whatever screen is open, with its way back.

import { Store } from './store';

/** How long it stays, and can be taken back. */
export const TOLD_MS = 8000;

export interface Told {
  text: string;
  /** It did not go. */
  failed?: boolean;
  undo?: (() => void) | null;
  /** The words of `undo`; else "Undo". */
  label?: string | null;
}

export const told = new Store<Told | null>(null);

let timer: ReturnType<typeof setTimeout> | undefined;

export function tell(next: Told | null): void {
  clearTimeout(timer);
  told.set(next);
  if (next) timer = setTimeout(() => told.set(null), TOLD_MS);
}
