// The project and the agent last chosen on this phone: what the next form starts from. The project
// kept on the Board counts too: the latest choice wins.

import { Store } from './store';

export interface LastChoice {
  project: string | null;
  /** By form and project: an agent of one project may not exist in another. */
  runners: Record<string, string>;
}

type Form = 'task' | 'agent';

const LAST = 'hp.last-choice';
const NONE: LastChoice = { project: null, runners: {} };

function kept(): LastChoice {
  try {
    return { ...NONE, ...(JSON.parse(localStorage.getItem(LAST) ?? '{}') as Partial<LastChoice>) };
  } catch {
    return NONE;
  }
}

export const lastChoice = new Store<LastChoice>(kept());

function remember(next: LastChoice): void {
  localStorage.setItem(LAST, JSON.stringify(next));
  lastChoice.set(next);
}

export function rememberProject(project: string): void {
  remember({ ...lastChoice.get(), project });
}

export function rememberRunner(form: Form, project: string, runner: string): void {
  const last = lastChoice.get();
  remember({ ...last, runners: { ...last.runners, [`${form}:${project}`]: runner } });
}

/** The one last chosen when it is still offered, otherwise the first. */
export function lastOr<T extends { id: string }>(offered: T[], id: string | null | undefined): T | undefined {
  return offered.find((other) => other.id === id) ?? offered[0];
}

export function lastRunner(last: LastChoice, form: Form, project: string | null | undefined): string | undefined {
  return last.runners[`${form}:${project}`];
}
