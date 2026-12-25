// What was just done on the points, with its "Undo". Kept outside the screens: a point that is
// dropped or deleted takes the reader back to the list, which says it.

import { api } from '../api/client';
import type { PointDoneView } from '../api/types/PointDoneView';
import type { PointHeldView } from '../api/types/PointHeldView';
import { UNDO_MS } from '../screens/since';
import { refresh } from './resource';
import { Store } from './store';

export interface Said {
  task: string;
  text: string;
  label: string | null;
  /** `null`: nothing to take back. */
  undo: (() => Promise<void>) | null;
  undone: string | null;
}

export const said = new Store<Said | null>(null);
/** The private points whose deletion is held: the list leaves them out meanwhile. */
export const held = new Store<readonly string[]>([]);
/** Why a held deletion did not go. */
export const refused = new Store<Error | null>(null);

let timer: ReturnType<typeof setTimeout> | undefined;

/** Says it for as long as it can be taken back. */
export function say(next: Said): void {
  clearTimeout(timer);
  said.set(next);
  timer = setTimeout(() => said.set(null), UNDO_MS);
}

export function sayDone(task: string, done: PointDoneView): void {
  const { undo } = done;
  say({
    task,
    text: done.text,
    label: undo?.label ?? null,
    undo: undo ? () => api.undoPoint(task, undo.call) : null,
    undone: undo?.undone ?? null,
  });
}

interface Waiting {
  task: string;
  point: string;
  timer: ReturnType<typeof setTimeout>;
}
const waiting = new Map<string, Waiting>();

function release(point: string): void {
  clearTimeout(waiting.get(point)?.timer);
  waiting.delete(point);
  held.set(held.get().filter((id) => id !== point));
}

/** A private point is deleted once "Undo" is gone: nothing brings it back afterwards. */
export function holdDeletion(task: string, point: string, words: PointHeldView): void {
  refused.set(null);
  const send = () =>
    void api.deletePrivatePoint(task, point).then(
      () => release(point),
      (error: Error) => {
        release(point);
        refused.set(error);
      },
    ).finally(refresh);
  waiting.set(point, { task, point, timer: setTimeout(send, UNDO_MS) });
  held.set([...held.get(), point]);
  say({ task, text: words.text, label: words.undo, undone: words.undone, undo: async () => release(point) });
}

/** The page leaves: what is held goes now. */
function flush(): void {
  for (const one of waiting.values()) {
    api.deletePrivatePointOnLeave(one.task, one.point);
    release(one.point);
  }
}
addEventListener('pagehide', flush);

export function forgetPointWords(): void {
  clearTimeout(timer);
  said.set(null);
  refused.set(null);
  for (const point of [...waiting.keys()]) release(point);
}
