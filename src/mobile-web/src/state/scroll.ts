// Where each screen was read. Every screen has its own `[data-scroll]` box, so the browser cannot
// put it back: the position is kept here, in memory, for each entry of the history.

/** How long a screen may take to become tall enough. */
export const RESTORE_MS = 5000;

const positions = new Map<number, number>();
let stop: (() => void) | null = null;

const box = () => document.querySelector<HTMLElement>('[data-scroll]');

export function saveScroll(entry: number): void {
  const at = box();
  // A conversation goes to its end by itself.
  if (at && !('follows' in at.dataset)) positions.set(entry, at.scrollTop);
  else positions.delete(entry);
}

/** A new entry: what was kept for it, and for those ahead, is about screens that are gone. */
export function forgetScrollFrom(entry: number): void {
  for (const key of positions.keys()) if (key >= entry) positions.delete(key);
}

/** Before another screen is drawn: a box that stays starts at the top. */
export function topScroll(): void {
  stopRestoring();
  const at = box();
  if (at) at.scrollTop = 0;
}

export function stopRestoring(): void {
  stop?.();
  stop = null;
}

const GESTURES = ['touchstart', 'pointerdown', 'wheel', 'keydown'] as const;

/** Puts the screen of `entry` back where it was, as soon as it is tall enough, unless the person scrolls. */
export function restoreScroll(entry: number): void {
  stopRestoring();
  const top = positions.get(entry);
  if (!top) return;
  const done = () => {
    const at = box();
    if (!at || at.scrollHeight - at.clientHeight < top) return false;
    at.scrollTop = top;
    return true;
  };
  if (done()) return;
  const again = () => {
    if (done()) stopRestoring();
  };
  const grown = new MutationObserver(again);
  grown.observe(document.body, { childList: true, subtree: true, characterData: true });
  // A picture that arrives makes the page taller without changing it.
  document.addEventListener('load', again, true);
  for (const gesture of GESTURES) addEventListener(gesture, stopRestoring, { capture: true, passive: true });
  const late = setTimeout(stopRestoring, RESTORE_MS);
  stop = () => {
    clearTimeout(late);
    grown.disconnect();
    document.removeEventListener('load', again, true);
    for (const gesture of GESTURES) removeEventListener(gesture, stopRestoring, { capture: true });
  };
}
