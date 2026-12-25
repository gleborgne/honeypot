// A card answered elsewhere, or a count that is over, leaves a list with the focus inside: a screen
// reader would start again from the top of the page. The focus goes to the title of the screen.

import { useLayoutEffect, useRef } from 'react';

export function useKeptFocus(): void {
  const last = useRef<Element | null>(null);
  useLayoutEffect(() => {
    const on = (event: FocusEvent) => (last.current = event.target as Element);
    // Left on purpose, not taken away: it is still there after the event.
    const out = () => {
      const left = last.current;
      setTimeout(() => {
        if (last.current === left && left?.isConnected && document.activeElement !== left) last.current = null;
      });
    };
    document.addEventListener('focusin', on);
    document.addEventListener('focusout', out);
    return () => {
      document.removeEventListener('focusin', on);
      document.removeEventListener('focusout', out);
    };
  }, []);
  useLayoutEffect(() => {
    if (!last.current || last.current.isConnected) return;
    last.current = null;
    if (document.activeElement === document.body) document.querySelector<HTMLElement>('.screen h1')?.focus({ preventScroll: true });
  });
}
