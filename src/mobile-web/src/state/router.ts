// Screens are addresses after `#`: the back button of the phone works, and the PC serves one page.

import { useSyncExternalStore } from 'react';

export type Route =
  | { name: 'board' }
  | { name: 'request'; id: string }
  | { name: 'request-diff'; id: string }
  | { name: 'task'; id: string; tab: 'thread' | 'progress' }
  | { name: 'document'; id: string; document: string }
  | { name: 'diff'; id: string }
  | { name: 'chats' }
  | { name: 'chat'; id: string }
  | { name: 'new-chat' }
  | { name: 'new-task' }
  | { name: 'settings' };

export function parseRoute(hash: string): Route {
  let parts: string[];
  try {
    parts = hash.replace(/^#\/?/, '').split('/').filter(Boolean).map(decodeURIComponent);
  } catch {
    return { name: 'board' };
  }
  const [head, id, sub, rest] = parts;
  if (head === 'requests' && id) return { name: sub === 'diff' ? 'request-diff' : 'request', id };
  if (head === 'tasks' && id) {
    if (sub === 'diff') return { name: 'diff', id };
    if (sub === 'documents' && rest) return { name: 'document', id, document: rest };
    return { name: 'task', id, tab: sub === 'progress' ? 'progress' : 'thread' };
  }
  if (head === 'chats') {
    if (id === 'new') return { name: 'new-chat' };
    return id ? { name: 'chat', id } : { name: 'chats' };
  }
  if (head === 'new') return { name: 'new-task' };
  if (head === 'settings') return { name: 'settings' };
  return { name: 'board' };
}

export function href(...parts: string[]): string {
  return `#/${parts.map(encodeURIComponent).join('/')}`;
}

/** `replace` keeps the screen left behind out of the history. */
export function go(to: string, replace = false): void {
  if (replace) location.replace(to);
  else location.hash = to;
}

function subscribe(listener: () => void): () => void {
  addEventListener('hashchange', listener);
  return () => removeEventListener('hashchange', listener);
}

export function useRoute(): Route {
  return parseRoute(useSyncExternalStore(subscribe, () => location.hash));
}
