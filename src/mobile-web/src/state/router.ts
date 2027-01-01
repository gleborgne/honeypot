// Screens are addresses after `#`: the back button of the phone works, and the PC serves one page.

import { useSyncExternalStore } from 'react';
import type { AgentPlace } from '../api/types/AgentPlace';
import type { FilterView } from '../api/types/FilterView';
import type { RequestCard } from '../api/types/RequestCard';
import { address, followBack, subscribe as follow, willReplace } from './navigation';

export type TaskTab = 'summary' | 'thread' | 'agents' | 'points' | 'file';

export type ProjectTab = 'overview' | 'chats' | 'memory' | 'pulls' | 'planned';

export type Route =
  | { name: 'board'; only?: FilterView }
  | { name: 'request'; id: string }
  /** In the pass of "Handle all": a task that stopped without a request, and the end of the pass. */
  | { name: 'stopped'; id: string }
  | { name: 'turns' }
  | { name: 'request-diff'; id: string }
  /** One request of a guided review. */
  | { name: 'review-point'; id: string; point: number }
  /** A part of the rest of the code of a guided review. */
  | { name: 'review-part'; id: string; part: string }
  /** The changes of one of them: a point, or a part. */
  | { name: 'review-diff'; id: string; what: string }
  | { name: 'task'; id: string; tab: TaskTab }
  /** One agent of a task: its order, its work, its words. */
  | { name: 'agent'; id: string; execution: string; agent: string }
  /** The form of one more agent. */
  | { name: 'new-agent'; id: string }
  /** `version` null: the newest one. */
  | { name: 'document'; id: string; document: string; version: number | null }
  | { name: 'compare'; id: string; document: string; from: number }
  | { name: 'diff'; id: string }
  /** What was asked of a task, to change it. */
  | { name: 'request-edit'; id: string }
  /** A start for later. */
  | { name: 'plan'; id: string }
  | { name: 'point'; id: string; point: number }
  | { name: 'private-point'; id: string; point: string }
  /** The review of a task by an agent, and the form that asks for it. */
  | { name: 'agent-review'; id: string }
  | { name: 'ask-review'; id: string }
  /** The code one of its remarks is about. */
  | { name: 'remark-code'; id: string; remark: string }
  /**
   * The team of agents of a task, and two versions of one of its files. `of`: what names the run the
   * team worked for, a request or a shared file; null: the offer, or the last team.
   */
  | { name: 'team'; id: string; of: string | null }
  | { name: 'versions'; id: string; which: string }
  | { name: 'projects' }
  | { name: 'project'; id: string; tab: ProjectTab }
  /** A task that comes back, to write or to change; `repeat` null: a new one. */
  | { name: 'repeat'; id: string; repeat: string | null }
  | { name: 'chat'; id: string }
  /** `project` null: the last one chosen. */
  | { name: 'new-chat'; project: string | null }
  /** What is left of the subscriptions. */
  | { name: 'accounts' }
  /** What only the human can try, over all the tasks. */
  | { name: 'to-try' }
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
  if (head === 'turns') return id ? { name: 'stopped', id } : { name: 'turns' };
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
    if (sub === 'request') return { name: 'request-edit', id };
    if (sub === 'plan') return { name: 'plan', id };
    if (sub === 'team') return { name: 'team', id, of: rest ?? null };
    if (sub === 'versions' && rest) return { name: 'versions', id, which: rest };
    if (sub === 'review') {
      if (rest === 'ask') return { name: 'ask-review', id };
      if (rest === 'code' && part) return { name: 'remark-code', id, remark: part };
      return { name: 'agent-review', id };
    }
    if (sub === 'points') {
      if (rest === 'private' && part) return { name: 'private-point', id, point: part };
      if (/^[1-9]\d{0,8}$/.test(rest ?? '')) return { name: 'point', id, point: Number(rest) };
      return { name: 'task', id, tab: 'points' };
    }
    if (sub === 'documents' && rest) {
      const version = /^[1-9]\d{0,8}$/.test(number ?? '') ? Number(number) : null;
      if (part === 'compare' && version !== null) return { name: 'compare', id, document: rest, from: version };
      return { name: 'document', id, document: rest, version: part === 'versions' ? version : null };
    }
    if (sub === 'agents' && rest === 'new' && !part) return { name: 'new-agent', id };
    if (sub === 'agents' && rest && part) return { name: 'agent', id, execution: rest, agent: part };
    return { name: 'task', id, tab: sub === 'thread' || sub === 'agents' || sub === 'file' ? sub : 'summary' };
  }
  if (head === 'chats') {
    if (id === 'new') return { name: 'new-chat', project: sub ?? null };
    // The chats are in their projects.
    return id ? { name: 'chat', id } : { name: 'projects' };
  }
  if (head === 'projects') {
    if (!id) return { name: 'projects' };
    if (sub === 'planned' && rest) return { name: 'repeat', id, repeat: rest === 'new' ? null : rest };
    const tab = sub === 'chats' || sub === 'memory' || sub === 'pulls' || sub === 'planned' ? sub : 'overview';
    return { name: 'project', id, tab };
  }
  if (head === 'accounts') return { name: 'accounts' };
  if (head === 'to-try') return { name: 'to-try' };
  if (head === 'new') return { name: 'new-task' };
  if (head === 'settings') return { name: 'settings' };
  return { name: 'board' };
}

export function href(...parts: string[]): string {
  return `#/${parts.map(encodeURIComponent).join('/')}`;
}

/** Where a request is answered: a team has its own screens. */
export function requestHref(card: RequestCard): string {
  if (card.team === 'offer') return href('tasks', card.task, 'team');
  // A task may have had several teams: the request names the one it comes from.
  if (card.team === 'team') return href('tasks', card.task, 'team', card.id);
  if (card.team === 'versions') return href('tasks', card.task, 'versions', card.id);
  return href('requests', card.id);
}

/** Where an agent of a task is read; `null`: the one that reads the work of the others. */
export function agentHref(task: string, place: AgentPlace | null): string {
  return place ? href('tasks', task, 'agents', place.execution, place.agent) : href('tasks', task, 'review');
}

/** A document of a task; `version` null: the newest one. */
export function documentHref(task: string, name: string, version: number | null = null): string {
  const base = ['tasks', task, 'documents', name];
  return version === null ? href(...base) : href(...base, 'versions', String(version));
}

/** `replace` keeps the screen left behind out of the history. */
export function go(to: string, replace = false): void {
  if (!replace) {
    location.hash = to;
    return;
  }
  willReplace(to);
  location.replace(to);
}

// Keep only the most recent navigation, in memory. No URL goes into performance entries.
let click: { hash: string; at: number } | undefined;
function onClick(event: MouseEvent) {
  const link = event.target instanceof Element ? event.target.closest('a') : null;
  click = link && link.hash !== location.hash && parseRoute(link.hash).name === 'agent'
    ? { hash: link.hash, at: performance.now() } : undefined;
  if (link instanceof HTMLAnchorElement && link.dataset['back'] !== undefined) followBack(link, event);
}

export function agentClick() {
  const last = click;
  click = undefined;
  return last?.hash === location.hash ? last.at : undefined;
}

function subscribe(listener: () => void): () => void {
  const unfollow = follow(listener);
  document.addEventListener('click', onClick, true);
  return () => {
    document.removeEventListener('click', onClick, true);
    unfollow();
  };
}

export function useRoute(): Route {
  return parseRoute(useSyncExternalStore(subscribe, address));
}
