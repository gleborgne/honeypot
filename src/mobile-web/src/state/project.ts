// The project this phone looks at: the Board, and "Handle all" with it. `null`: all of them.

import { api } from '../api/client';
import type { BoardView } from '../api/types/BoardView';
import type { TaskRow } from '../api/types/TaskRow';
import { rememberProject } from './last-choice';
import { lastRead, useResource, type Resource } from './resource';
import { Store, useStore } from './store';

const PROJECT = 'hp.project';

export const project = new Store<string | null>(localStorage.getItem(PROJECT));

/** A task as a list on screen just said it: its page opens under its name while it is read. */
export function rowOf(id: string): TaskRow | undefined {
  const only = project.get();
  const board = lastRead<BoardView>(only === null ? 'board' : `board:${only}`) ?? lastRead<BoardView>('board');
  return board?.groups.flatMap((group) => group.rows).find((row) => row.id === id);
}

export function chooseProject(id: string | null): void {
  if (id === null) localStorage.removeItem(PROJECT);
  else localStorage.setItem(PROJECT, id);
  project.set(id);
  if (id !== null) rememberProject(id);
}

/** The Board of the chosen project. */
export function useBoard(): Resource<BoardView> {
  const only = useStore(project);
  return useResource(only === null ? 'board' : `board:${only}`, () => api.board(only));
}
