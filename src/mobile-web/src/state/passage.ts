// The passage of a document the reader selected, with the selection of the phone itself.

import { useCallback, useEffect, useState, type RefObject } from 'react';

export interface Passage {
  quote: string;
  range: Range;
}

/** The handles of a selection move by small steps: it is read once they rest. */
export const REST_MS = 250;
const NAME = 'passage';

function selected(box: HTMLElement | null): Passage | null {
  const selection = getSelection();
  if (!box || !selection || selection.isCollapsed || selection.rangeCount === 0) return null;
  const range = selection.getRangeAt(0);
  const quote = selection.toString().trim();
  return quote && box.contains(range.commonAncestorContainer) ? { quote, range: range.cloneRange() } : null;
}

/** `null` while nothing of `box` is selected. `clear` drops the selection too. */
export function usePassage(box: RefObject<HTMLElement | null>, active: boolean): { passage: Passage | null; clear: () => void } {
  const [passage, setPassage] = useState<Passage | null>(null);
  useEffect(() => {
    if (!active) return;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const changed = () => {
      clearTimeout(timer);
      timer = setTimeout(() => setPassage(selected(box.current)), REST_MS);
    };
    const key = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && !document.querySelector('dialog[open]') && selected(box.current)) getSelection()?.removeAllRanges();
    };
    document.addEventListener('selectionchange', changed);
    document.addEventListener('keydown', key);
    return () => {
      clearTimeout(timer);
      document.removeEventListener('selectionchange', changed);
      document.removeEventListener('keydown', key);
      setPassage(null);
    };
  }, [box, active]);
  const clear = useCallback(() => {
    getSelection()?.removeAllRanges();
    setPassage(null);
  }, []);
  return { passage, clear };
}

/** Keeps the passage visible while a sheet is open: the browser may drop its selection then. */
export function useMarked(range: Range | null): void {
  useEffect(() => {
    // Newly available: without it the sheet still quotes the passage.
    if (!range || typeof Highlight === 'undefined' || !CSS.highlights) return;
    CSS.highlights.set(NAME, new Highlight(range));
    return () => void CSS.highlights.delete(NAME);
  }, [range]);
}

/** The paragraphs of a document, for whoever does not select text with a finger. */
export function passagesOf(box: HTMLElement): HTMLElement[] {
  const blocks = 'p, li, h1, h2, h3, h4, h5, h6, pre, blockquote, tr';
  return Array.from(box.querySelectorAll<HTMLElement>(blocks)).filter(
    (block) => block.textContent?.trim() && !block.parentElement?.closest('li, blockquote, tr'),
  );
}

export function select(block: HTMLElement): void {
  getSelection()?.selectAllChildren(block);
}
