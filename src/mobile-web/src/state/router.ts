// Screens are addresses after `#`: the back button of the phone works, and the PC serves one page.

import { useSyncExternalStore } from 'react';
import type { FilterView } from '../api/types/FilterView';

export type Route =
  | { name: 'board'; only?: FilterView }
  | { name: 'request'; id: string }
  | { name: 'request-diff'; id: string }
  /** One request of a guided review. */
  | { name: 'review-point'; id: string; point: number }
  /** A part of the rest of the code of a guided review. */
  | { name: 'review-part'; id: string; part: string }
  /** The changes of one of them: a point, or a part. */
  | { name: 'review-diff'; id: string; what: string }
  | { name: 'task'; id: string; tab: 'thread' | 'progress' }
  /** `version` null: the newest one. */
  | { name: 'document'; id: string; document: string; version: number | null }
  | { name: 'compare'; id: string; document: string; from: number }
  | { name: 'diff'; id: string }
  | { name: 'points'; id: string }
  | { name: 'point'; id: string; point: number }
  | { name: 'private-point'; id: string; point: string }
  | { name: 'chats' }
  | { name: 'chat'; id: string }
  | { name: 'new-chat' }
  | { name: 'new-task' }
  | { name: 'settings' };

const FILTERS: Record<FilterView, true> = {
  decisions: true,
  finished: true,
  documents: true,
  circles: true,
  points_to_check: true,
  forgotten: true,
  yours: true,
  blocked: true,
  new: true,
};

export function parseRoute(hash: string): Route {
  let parts: string[];
  try {
    parts = hash.replace(/^#\/?/, '').split('/').filter(Boolean).map(decodeURIComponent);
  } catch {
    return { name: 'board' };
  }
  const [head, id, sub, rest, part, number] = parts;
  if (head === 'only' && id && Object.hasOwn(FILTERS, id)) return { name: 'board', only: id as FilterView };
  if (head === 'requests' && id) {
    if (sub === 'review') {
      if (rest === 'diff' && part) return { name: 'review-diff', id, what: part };
      if (rest === 'code' && part) return { name: 'review-part', id, part };
      if (/^[1-9]\d{0,8}$/.test(rest ?? '')) return { name: 'review-point', id, point: Number(rest) };
    }
    return { name: sub === 'diff' ? 'request-diff' : 'request', id };
  }
  if (head === 'tasks' && id) {
    if (sub === 'diff') return { name: 'diff', id };
    if (sub === 'points') {
      if (rest === 'private' && part) return { name: 'private-point', id, point: part };
      if (/^[1-9]\d{0,8}$/.test(rest ?? '')) return { name: 'point', id, point: Number(rest) };
      return { name: 'points', id };
    }
    if (sub === 'documents' && rest) {
      const version = /^[1-9]\d{0,8}$/.test(number ?? '') ? Number(number) : null;
      if (part === 'compare' && version !== null) return { name: 'compare', id, document: rest, from: version };
      return { name: 'document', id, document: rest, version: part === 'versions' ? version : null };
    }
    return { name: 'task', id, tab: sub === 'thread' ? 'thread' : 'progress' };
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

/** A document of a task; `version` null: the newest one. */
export function documentHref(task: string, name: string, version: number | null = null): string {
  const base = ['tasks', task, 'documents', name];
  return version === null ? href(...base) : href(...base, 'versions', String(version));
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
