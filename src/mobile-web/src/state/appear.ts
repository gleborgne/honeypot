// The soft entry of what a tap makes appear inside a screen. It is played from code, once, on the
// element that came: a refresh or a draw cannot play it again, and what was there when the screen
// opened never plays it. Pages, sheets and messages are in styles/motion.css and state/navigation.ts.

import { useLayoutEffect, useRef } from 'react';
import { flushSync } from 'react-dom';

/** Whether the person acted on the screen that is drawn. */
let acted = false;

for (const event of ['click', 'change']) document.addEventListener(event, () => (acted = true), true);

/** A `<details>` that the person opens: what it held folded fades in. */
document.addEventListener(
  'toggle',
  (event) => {
    const details = event.target;
    if (acted && details instanceof HTMLDetailsElement && details.open) Array.from(details.children).slice(1).forEach(fadeIn);
  },
  true,
);

/** Another screen is drawn: what it holds was not asked for. */
export function newScreen(): void {
  acted = false;
}

export function reducedMotion(): boolean {
  return window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false;
}

/** A variable of styles/motion.css; the build may write `120ms` as `.12s`. */
function milliseconds(value: string, fallback: number): number {
  const number = parseFloat(value);
  if (Number.isNaN(number)) return fallback;
  return value.trim().endsWith('ms') ? number : number * 1000;
}

/** As a `ref`, for what can never be there when a screen opens. */
export function fadeIn(node: Element | null): void {
  if (!node?.animate || reducedMotion()) return;
  const style = getComputedStyle(document.documentElement);
  node.animate([{ opacity: 0, offset: 0 }], {
    duration: milliseconds(style.getPropertyValue('--motion-tab'), 120),
    easing: style.getPropertyValue('--motion-ease').trim() || 'ease-out',
  });
}

/** As a `ref`: fades in what comes after the person acted on this screen. */
export function appear(node: Element | null): void {
  if (acted) fadeIn(node);
}

/** For what stays in the page and is shown or filled later: fades when `shown` becomes true. */
export function useAppearWhen<T extends Element>(shown: boolean) {
  const ref = useRef<T>(null);
  const before = useRef(shown);
  useLayoutEffect(() => {
    if (shown && !before.current) appear(ref.current);
    before.current = shown;
  }, [shown]);
  return ref;
}

/** Makes a change the person asked for, and fades in the children of `box` that it shows. */
export function reveal(box: Element | null | undefined, change: () => void): void {
  const seen = new Set(Array.from(box?.children ?? []).filter((child) => !(child as HTMLElement).hidden));
  flushSync(change);
  for (const child of Array.from(box?.children ?? [])) {
    if (!seen.has(child) && !(child as HTMLElement).hidden) fadeIn(child);
  }
}
