// What is being written, kept in memory per conversation. A send that fails keeps the text, and
// trying again reuses the same key, so the PC does the thing once.

import { newKey } from '../api/key';
import { Store } from './store';
import type { ImageBody } from '../api/types/ImageBody';

export interface Picture {
  body: ImageBody;
  /** For the thumbnail. */
  blob: Blob;
}

export interface Draft {
  text: string;
  images: Picture[];
  /** `null` until a send, and again as soon as the content changes. */
  key: string | null;
  sending: boolean;
  error: string | null;
}

const EMPTY: Draft = { text: '', images: [], key: null, sending: false, error: null };

const drafts = new Map<string, Store<Draft>>();

export function draft(scope: string): Store<Draft> {
  let store = drafts.get(scope);
  if (!store) {
    store = new Store<Draft>(EMPTY);
    drafts.set(scope, store);
  }
  return store;
}

export function forgetDrafts(): void {
  drafts.clear();
}

export function edit(store: Store<Draft>, change: Partial<Pick<Draft, 'text' | 'images'>>): void {
  store.set({ ...store.get(), ...change, key: null, error: null });
}

/**
 * Sends the draft once. `undefined` when it did not go: the draft is then as it was, with the
 * reason in `error`.
 */
export async function submit<T>(
  store: Store<Draft>,
  post: (key: string, text: string, images: ImageBody[]) => Promise<T>,
  wording: (error: Error) => string,
): Promise<{ value: T } | undefined> {
  const before = store.get();
  if (before.sending) return undefined;
  const key = before.key ?? newKey();
  store.set({ ...before, key, sending: true, error: null });
  try {
    const value = await post(
      key,
      before.text.trim(),
      before.images.map((picture) => picture.body),
    );
    store.set(EMPTY);
    return { value };
  } catch (error) {
    store.set({ ...store.get(), sending: false, error: wording(error as Error) });
    return undefined;
  }
}
