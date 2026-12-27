// "Handle all": one pass through what waits for the human, in the order of the PC. The order is kept
// while the Board changes under it, and what was skipped does not come back before the end.

import type { BoardView } from '../api/types/BoardView';
import type { TurnView } from '../api/types/TurnView';
import { href, requestHref } from './router';

/** The end of the list: what is left. */
export const END = '#/turns';

let turns: TurnView[] = [];
const passed = new Set<string>();
const answered = new Set<string>();

/** A task that stopped without a request. */
export const taskKey = (task: string): string => `task:${task}`;

const keyOf = (turn: TurnView): string => turn.request ?? taskKey(turn.task);

export function turnHref(turn: TurnView, board: BoardView): string {
  if (turn.request === null) return href('turns', turn.task);
  const card = board.requests.find((request) => request.id === turn.request);
  return card ? requestHref(card) : href('requests', turn.request);
}

/** "Handle all": says where the pass starts. */
export function startPass(board: BoardView): void {
  forgetPass();
  follow(board.turns);
}

/** A pass over several things is under way. */
export const passing = (): boolean => turns.length > 1;

export function forgetPass(): void {
  turns = [];
  passed.clear();
  answered.clear();
}

/** What came meanwhile goes after the rest of its part. */
function follow(open: TurnView[]): void {
  const known = new Set(turns.map(keyOf));
  const all = [...turns, ...open.filter((turn) => !known.has(keyOf(turn)))];
  turns = [...all.filter((turn) => turn.holds), ...all.filter((turn) => !turn.holds)];
}

export interface Place {
  /** Where this one is, in tasks. `null`: it is not one of those that wait. */
  tasks: { n: number; total: number; holds: boolean } | null;
  /** Where it is among the requests of its task, when there are several. */
  requests: { n: number; total: number } | null;
  /** There is something else than this one in the pass. */
  several: boolean;
  /** Where to go after this one: the next turn, the end of the list, or the tasks. */
  next: { to: string; kind: 'turn' | 'end' | 'tasks' };
}

const tasksOf = (list: TurnView[]): string[] => [...new Set(list.map((turn) => turn.task))];

export function placeOf(board: BoardView | undefined, key: string): Place {
  const open = board?.turns ?? [];
  const has = () => turns.some((turn) => keyOf(turn) === key);
  if (turns.length > 0) follow(open);
  if (!has() && open.some((turn) => keyOf(turn) === key)) follow(open);
  const index = turns.findIndex((turn) => keyOf(turn) === key);
  const here = turns[index];

  const waiting = new Set(open.map(keyOf));
  const free = (turn: TurnView) => {
    const other = keyOf(turn);
    return other !== key && waiting.has(other) && !passed.has(other) && !answered.has(other);
  };
  // Opened by its address: nothing says that the person goes through the others.
  const list = here ? turns : open;
  const found = list.slice(index + 1).find(free) ?? list.slice(0, Math.max(index, 0)).find(free);
  const left = open.some((turn) => keyOf(turn) !== key && !answered.has(keyOf(turn)));
  const next: Place['next'] =
    found && board ? { to: turnHref(found, board), kind: 'turn' } : left ? { to: END, kind: 'end' } : { to: '#/', kind: 'tasks' };
  if (!here) return { tasks: null, requests: null, several: false, next };

  const part = turns.filter((turn) => turn.holds === here.holds);
  const tasks = tasksOf(part);
  const same = part.filter((turn) => turn.task === here.task);
  return {
    tasks: { n: tasks.indexOf(here.task) + 1, total: tasks.length, holds: here.holds },
    requests: same.length > 1 ? { n: same.indexOf(here) + 1, total: same.length } : null,
    several: turns.length > 1,
    next,
  };
}

export function markPassed(key: string): void {
  passed.add(key);
}

/** Answered from here: it is not shown again, even before the Board says that it is gone. */
export function markAnswered(key: string): void {
  answered.add(key);
  passed.delete(key);
}

export interface Left {
  /** One line per task, on the first thing it waits for. */
  lines: TurnView[];
  /** How many of these tasks were skipped in this pass. */
  passed: number;
}

export function leftOf(board: BoardView): Left {
  const open = board.turns.filter((turn) => !answered.has(keyOf(turn)));
  const lines = tasksOf(open).flatMap((task) => open.find((turn) => turn.task === task) ?? []);
  const skipped = tasksOf(open.filter((turn) => passed.has(keyOf(turn))));
  return { lines, passed: skipped.length };
}

/** A new pass over what is left; says where it starts. */
export function passAgain(board: BoardView): string {
  const left = board.turns.filter((turn) => !answered.has(keyOf(turn)));
  turns = left;
  passed.clear();
  const [first] = left;
  return first ? turnHref(first, board) : '#/';
}
