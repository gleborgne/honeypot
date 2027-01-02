// What is being written, kept in memory per conversation. A send that fails keeps the text. After a
// lost answer, trying again reuses the same key, so the PC does the thing once, as long as the
// pairing is the same one. A message keeps its key in the journal of the PC; for the rest, a PC that
// restarted forgot the keys. Otherwise the person is told to check, and what they send next is new.

import { Cancelled } from '../api/answer';
import { ApiError, pairingId, Unreachable } from '../api/http';
import { newKey } from '../api/key';
import { Store } from './store';
import type { ImageBody } from '../api/types/ImageBody';
import type { ImportedTicket } from '../api/types/ImportedTicket';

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
  /** Pictures picked and not ready yet: nothing is sent while there are some. */
  pending: number;
  /** Why a picture could not be added. */
  pictureError: string | null;
  /**
   * What the send whose answer never came asked for, besides the content: the PC may have done it,
   * so it is asked again as it was.
   */
  uncertain: string | null;
  /** The pairing that sent `key`. */
  by: string | null;
  /** Where it goes and who does it, as chosen or as last sent. `null`: the first one offered. */
  target: Target;
  /** The ticket a new task comes from. */
  ticket: Pick<ImportedTicket, 'url' | 'reference' | 'own'> | null;
}

export interface Target {
  project: string | null;
  runner: string | null;
}

const EMPTY: Draft = { text: '', images: [], key: null, sending: false, error: null, pending: 0, pictureError: null, uncertain: null, by: null, target: { project: null, runner: null }, ticket: null };

const drafts = new Map<string, Store<Draft>>();

export function draft(scope: string): Store<Draft> {
  let store = drafts.get(scope);
  if (!store) {
    store = new Store<Draft>(EMPTY);
    drafts.set(scope, store);
  }
  return store;
}

/** A draft of one sheet, forgotten with it: its photos and why one could not be added. */
export function blank(): Store<Draft> {
  return new Store<Draft>(EMPTY);
}

export function forgetDrafts(): void {
  drafts.clear();
}

export function edit(store: Store<Draft>, change: Partial<Pick<Draft, 'text' | 'images' | 'target' | 'ticket'>>): void {
  store.set({ ...store.get(), ...change, key: null, error: null, pictureError: null, uncertain: null });
}

/** What was on screen when it was sent stays the choice, whatever comes first in the list later. */
export function aim(store: Store<Draft>, target: Target): void {
  if (!store.get().sending) store.set({ ...store.get(), target });
}

/** A draft that could not be sent where it was written, kept where it can be sent again. */
export function keep(scope: string, content: Pick<Draft, 'text' | 'images'>, error: string): void {
  draft(scope).set({ ...EMPTY, text: content.text, images: content.images, error });
}

/** Adds pictures once they are ready, counting them in the meantime. */
export async function addPictures(store: Store<Draft>, ready: Promise<Picture>[], failed: string): Promise<void> {
  store.set({ ...store.get(), pending: store.get().pending + ready.length, pictureError: null });
  const settled = await Promise.allSettled(ready);
  const pictures = settled.flatMap((result) => (result.status === 'fulfilled' ? [result.value] : []));
  const now = store.get();
  const next = { ...now, pending: now.pending - ready.length, pictureError: pictures.length < ready.length ? failed : null };
  store.set(pictures.length > 0 ? { ...next, images: [...now.images, ...pictures], key: null, error: null, uncertain: null } : next);
}

/**
 * Sends the draft once. `undefined` when it did not go: the draft is then as it was, with the
 * reason in `error`. `lasting`: the PC knows the key even after a restart, so the same content goes
 * again under the same key, whatever became of the first try.
 */
export async function submit<T>(
  store: Store<Draft>,
  post: (key: string, text: string, images: ImageBody[]) => Promise<T>,
  wording: (error: Error) => string,
  asked: () => string = () => '',
  lasting = false,
): Promise<{ value: T } | undefined> {
  const before = store.get();
  if (before.sending || before.pending > 0) return undefined;
  const by = pairingId();
  if (before.uncertain !== null && before.by !== by) {
    // The PC would take the key as new from another pairing: nothing is sent, and no consent holds.
    const unknown = new ApiError(0, { code: 'not_confirmed', message: '', answered: null });
    store.set({ ...before, key: null, uncertain: null, error: wording(unknown) });
    return undefined;
  }
  const key = before.key ?? newKey();
  store.set({ ...before, key, by, sending: true, error: null });
  try {
    const value = await post(
      key,
      before.text.trim(),
      before.images.map((picture) => picture.body),
    );
    store.set(EMPTY);
    return { value };
  } catch (error) {
    const now = store.get();
    if (error instanceof Cancelled) {
      store.set({ ...now, sending: false, key: null });
      return undefined;
    }
    const code = error instanceof ApiError ? error.code : null;
    // The pictures are there already: only the text is left to send, as something new.
    const partly = code === 'partly_sent';
    // The PC had this key with something else, what it was about is no more, or it answers that it
    // cannot tell (and would say so again for this key): it is spent.
    const unsure = code === 'not_confirmed';
    const spent = partly || code === 'key_reused' || code === 'recipe_changed' || (unsure && !lasting);
    store.set({
      ...now,
      images: partly ? [] : now.images,
      sending: false,
      error: wording(error as Error),
      key: spent ? null : key,
      uncertain: error instanceof Unreachable || (unsure && lasting) ? asked() : null,
    });
    return undefined;
  }
}
