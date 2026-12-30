// The project this phone looks at: the Board, and "Handle all" with it. `null`: all of them.

import { api } from '../api/client';
import type { BoardView } from '../api/types/BoardView';
import { rememberProject } from './last-choice';
import { useResource, type Resource } from './resource';
import { Store, useStore } from './store';

const PROJECT = 'hp.project';

export const project = new Store<string | null>(localStorage.getItem(PROJECT));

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
