// Mermaid diagrams, drawn by the phone for its own width. The library is only fetched when a text
// holds a diagram. A drawing is shown as a picture: the page takes nothing from it, neither its
// styles nor its links.

import { theme } from '../state/theme';

export interface Drawing {
  /** A `blob:` address. */
  url: string;
  width: number;
}

const dark = () => matchMedia('(prefers-color-scheme: dark)');

function isDark(): boolean {
  const chosen = theme.get();
  return chosen === 'auto' ? dark().matches : chosen === 'dark';
}

/** Calls `changed` when the page turns light or dark. */
export function onLook(changed: () => void): () => void {
  const look = dark();
  look.addEventListener('change', changed);
  const stop = theme.subscribe(changed);
  return () => {
    look.removeEventListener('change', changed);
    stop();
  };
}

let count = 0;

/** Throws when the text is no diagram. The caller revokes the address. */
export async function draw(source: string, room: number): Promise<Drawing> {
  const { default: mermaid } = await import('mermaid');
  const { svg, width } = await mermaid.render(`diagram-${++count}`, source, {
    availableWidth: room,
    config: { theme: isDark() ? 'dark' : 'default' },
  });
  return { url: URL.createObjectURL(new Blob([svg], { type: 'image/svg+xml' })), width };
}
