// How this phone shows the Board: cards, or one line for each task.

import { Store } from './store';

export type BoardLook = 'cards' | 'list';

const LOOK = 'hp.board';

export const boardLook = new Store<BoardLook>(localStorage.getItem(LOOK) === 'list' ? 'list' : 'cards');

export function chooseLook(look: BoardLook): void {
  localStorage.setItem(LOOK, look);
  boardLook.set(look);
}
