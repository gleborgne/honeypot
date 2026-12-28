// The cards of finished tasks shown whole. Kept while the page lives: a task opened then left
// gives back the Board as it was.

import { Store } from './store';

export const openCards = new Store<ReadonlySet<string>>(new Set());

export function toggleCard(task: string): void {
  const next = new Set(openCards.get());
  if (!next.delete(task)) next.add(task);
  openCards.set(next);
}
