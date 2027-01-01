// From one address to the next: which way the person goes, the transition that shows it, and the
// place each screen was read at. The address to draw changes here, and only here.

import { flushSync } from 'react-dom';
import { newScreen, reducedMotion } from './appear';
import { forgetScrollFrom, restoreScroll, saveScroll, stopRestoring, topScroll } from './scroll';

/** `next` and `previous`: a tab at the right or at the left. `swap`: one screen in place of another. */
export type Motion = 'forward' | 'back' | 'next' | 'previous' | 'swap';

/** The entry of the history the browser is on, and the one whose screen is drawn. */
let entry = 0;
let drawn = 0;
/** The address of each entry seen since the page was loaded. */
const addresses = new Map<number, string>();
/** The address to draw; a transition holds the old one while the browser takes its picture. */
let shown = '';
let waiting: { back: boolean } | null = null;
let running: ViewTransition | null = null;
/** Said by who navigates, before the browser tells. */
let replacing: string | null = null;
let returning: string | null = null;
/** A return through the history is on its way: a second tap must not go further back. */
let leaving = false;

const listeners = new Set<() => void>();

const same = (a: string) => a.replace(/^#\/?/, '');

function tag(): void {
  history.replaceState({ ...(history.state as object | null), hp: entry }, '');
}

function tagged(): number | null {
  const state = history.state as { hp?: unknown } | null;
  return typeof state?.hp === 'number' ? state.hp : null;
}

/** The tabs as they are drawn, from left to right. */
const BAR = ['', 'projects', 'accounts'];
const TABS: Record<string, string[]> = {
  tasks: ['', 'thread', 'agents', 'points', 'file'],
  projects: ['', 'chats', 'memory', 'pulls', 'planned'],
};

/** The row of tabs an address belongs to (of one task, of one project, or the bar at the bottom), and its place in it. */
function tabOf(hash: string): { row: string; at: number } | null {
  const parts = same(hash).split('/').filter(Boolean);
  const [head = '', id, sub = ''] = parts;
  if (parts.length < 2) return BAR.includes(head) ? { row: 'bar', at: BAR.indexOf(head) } : null;
  const at = parts.length < 4 ? (TABS[head]?.indexOf(sub) ?? -1) : -1;
  return at < 0 ? null : { row: `${head}/${id}`, at };
}

/** Which way the tabs go, when both addresses are in the same row. */
function beside(from: string, to: string): Motion | null {
  const [a, b] = [tabOf(from), tabOf(to)];
  if (!a || !b || a.row !== b.row) return null;
  return b.at > a.at ? 'next' : 'previous';
}

function mayAnimate(event: Event | null): boolean {
  if (typeof document.startViewTransition !== 'function' || document.visibilityState === 'hidden') return false;
  // The browser showed the change itself, as the swipe back of iOS does.
  if (event && 'hasUAVisualTransition' in event && event.hasUAVisualTransition) return false;
  return !reducedMotion();
}

/**
 * A screen that takes the place of another shows other content: the next one of "Handle all" or of
 * a guided review goes forward, the way back to what holds it goes back, the rest only fades.
 */
function instead(from: string, to: string): Motion {
  const [a, b] = [same(from), same(to)];
  if (a.startsWith(`${b}/`)) return 'back';
  const pass = /^(requests|turns)(\/|$)/;
  return pass.test(a) && pass.test(b) ? 'forward' : 'swap';
}

/**
 * While a transition runs, the browser gives every tap to the root of the page, whatever is under
 * the finger. The tap ends the transition and goes to the link under it. Never to a button: the
 * person has not seen the new screen, and a second tap must not allow, delete or send anything.
 */
function tapThrough(event: MouseEvent): void {
  if (!running || event.target !== document.documentElement) return;
  running.skipTransition();
  const meant = document.elementFromPoint?.(event.clientX, event.clientY);
  meant?.closest<HTMLElement>('a[href]')?.click();
}

function draw(): void {
  if (!waiting) return;
  const { back } = waiting;
  waiting = null;
  topScroll();
  newScreen();
  shown = location.hash;
  drawn = entry;
  flushSync(() => listeners.forEach((listener) => listener()));
  if (back) restoreScroll(entry);
}

function show(motion: Motion | null, back: boolean, event: Event): void {
  waiting = { back };
  if (!motion || !mayAnimate(event)) {
    running?.skipTransition();
    draw();
    return;
  }
  const root = document.documentElement;
  root.dataset['motion'] = motion;
  // A transition still running is ended by the browser: the latest address is the one drawn.
  const transition = document.startViewTransition(draw);
  running = transition;
  // Skipped for another one: nothing to do.
  transition.ready.catch(() => {});
  void transition.finished.finally(() => {
    if (running !== transition) return;
    running = null;
    delete root.dataset['motion'];
  });
}

/** On `popstate`, which comes first and says what the browser showed, and on `hashchange`. */
function moved(event: Event): void {
  const hash = location.hash;
  const at = tagged();
  const before = addresses.get(entry) ?? '';
  leaving = false;
  if (hash === before && (at === entry || at === null)) {
    // The same address again.
    if (at === null) tag();
    return;
  }
  // The screen still drawn is the one of `drawn`.
  if (!waiting) saveScroll(drawn);
  const returned = at !== null && at !== entry;
  let motion: Motion | null = null;
  if (returned) {
    motion = at < entry ? 'back' : 'forward';
    entry = at;
  } else if (at === null && (replacing === null || same(replacing) !== same(hash))) {
    motion = returning !== null && same(returning) === same(hash) ? 'back' : 'forward';
    entry += 1;
    forgetScrollFrom(entry);
    for (const key of addresses.keys()) if (key > entry) addresses.delete(key);
  } else {
    motion = instead(before, hash);
  }
  if (motion) motion = beside(before, hash) ?? motion;
  replacing = null;
  returning = null;
  tag();
  addresses.set(entry, hash);
  show(motion, returned, event);
}

/** The next address takes the place of this one. */
export function willReplace(to: string): void {
  replacing = to;
}

/** A way back drawn as a link: it goes back in the history when the screen it names is there. */
export function followBack(link: HTMLAnchorElement, event: MouseEvent): void {
  if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey) return;
  if (leaving) {
    event.preventDefault();
    return;
  }
  for (let earlier = entry - 1; earlier >= 0; earlier -= 1) {
    const address = addresses.get(earlier);
    if (address === undefined || same(address) !== same(link.hash)) continue;
    event.preventDefault();
    leaving = true;
    history.go(earlier - entry);
    return;
  }
  returning = link.hash;
}

export function address(): string {
  return listeners.size ? shown : location.hash;
}

export function subscribe(listener: () => void): () => void {
  if (!listeners.size) {
    shown = location.hash;
    entry = tagged() ?? 0;
    drawn = entry;
    tag();
    addresses.set(entry, shown);
    addEventListener('popstate', moved);
    addEventListener('hashchange', moved);
    document.addEventListener('click', tapThrough, true);
  }
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
    if (listeners.size) return;
    removeEventListener('popstate', moved);
    removeEventListener('hashchange', moved);
    document.removeEventListener('click', tapThrough, true);
    running?.skipTransition();
    stopRestoring();
    addresses.clear();
    forgetScrollFrom(0);
    waiting = null;
    leaving = false;
    replacing = returning = null;
  };
}
