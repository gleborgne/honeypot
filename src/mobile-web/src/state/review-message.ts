// The message of the corrections of a guided review: typed on the phone, kept by the PC as the
// draft of the review, one per review. What is typed stays here until the PC has it: a cut
// connection loses nothing. Another device may have written meanwhile: the human then chooses.

import { api } from '../api/client';
import type { GuidedConflict } from '../api/types/GuidedConflict';
import type { GuidedDraft } from '../api/types/GuidedDraft';
import { Store } from './store';

export interface Message {
  text: string;
  /** As the PC has it. */
  saved: string;
  /** What the next save and the answer name. */
  revision: number;
  conflict: GuidedConflict | null;
  /** Read from the PC at least once. */
  known: boolean;
}

const EMPTY: Message = { text: '', saved: '', revision: 0, conflict: null, known: false };

/** How long after the last key it is saved. */
export const SAVE_MS = 800;

interface Entry {
  store: Store<Message>;
  /** One save at a time, in the order asked. */
  queue: Promise<unknown>;
  timer: ReturnType<typeof setTimeout> | undefined;
}

const all = new Map<string, Entry>();

function entry(id: string): Entry {
  let found = all.get(id);
  if (!found) {
    found = { store: new Store<Message>(EMPTY), queue: Promise.resolve(), timer: undefined };
    all.set(id, found);
  }
  return found;
}

export function message(id: string): Store<Message> {
  return entry(id).store;
}

export function forgetReviews(): void {
  for (const one of all.values()) clearTimeout(one.timer);
  all.clear();
}

/** What the PC has, read again. It never replaces words the PC does not have yet. */
export function adopt(id: string, draft: GuidedDraft): void {
  const { store } = entry(id);
  const now = store.get();
  if (now.known && (now.text !== now.saved || now.conflict || draft.revision < now.revision)) return;
  if (now.known && now.text === draft.message && now.revision === draft.revision) return;
  store.set({ text: draft.message, saved: draft.message, revision: draft.revision, conflict: null, known: true });
}

/**
 * Saves what is typed, after the saves already asked. `false`: another device wrote since, and the
 * human has to choose. Fails when the PC does not take it: the words stay.
 */
export function flush(id: string): Promise<boolean> {
  const one = entry(id);
  clearTimeout(one.timer);
  const run = async () => {
    const { store } = one;
    const { text, saved, revision, conflict } = store.get();
    if (conflict) return false;
    if (text === saved) return true;
    const result = await api.reviewDraft(id, { message: text, revision });
    const now = store.get();
    if (result.conflict) {
      store.set({ ...now, revision: result.revision, conflict: result.conflict });
      return false;
    }
    store.set({ ...now, saved: text, revision: result.revision });
    return true;
  };
  const done = one.queue.then(run, run);
  one.queue = done.catch(() => {});
  return done;
}

export function write(id: string, text: string): void {
  const one = entry(id);
  one.store.set({ ...one.store.get(), text });
  clearTimeout(one.timer);
  // A save that does not go is tried again with the next key, or before the answer leaves.
  one.timer = setTimeout(() => void flush(id).catch(() => {}), SAVE_MS);
}

/** The other version replaces what was typed here. */
export function takeOther(id: string, other: GuidedDraft): void {
  entry(id).store.set({ text: other.message, saved: other.message, revision: other.revision, conflict: null, known: true });
}

/** What was typed here replaces the other version. */
export function keepMine(id: string, other: GuidedDraft): Promise<boolean> {
  const { store } = entry(id);
  store.set({ ...store.get(), saved: other.message, revision: other.revision, conflict: null, known: true });
  return flush(id);
}

/** The answer left with it: the PC emptied its draft. */
export function sent(id: string): void {
  clearTimeout(all.get(id)?.timer);
  all.delete(id);
}
