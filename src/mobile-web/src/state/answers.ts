// The answers chosen for the questions of the documents of a task, kept while the reader goes from
// the task to a document and back. None leaves before the button that sends them all.

import type { GivenAnswerBody } from '../api/types/GivenAnswerBody';
import type { QuestionView } from '../api/types/QuestionView';
import { Store } from './store';

/** A choice, or own words. `mark`: of the question that was read. */
export type Chosen = { mark: string | null } & ({ option: string } | { text: string });
type AllChosen = Readonly<Record<string, Chosen>>;

const NONE: AllChosen = {};
const tasks = new Map<string, Store<AllChosen>>();

export const questionKey = (question: QuestionView) => `${question.document}/${question.id}`;

export function chosenIn(task: string): Store<AllChosen> {
  let store = tasks.get(task);
  if (!store) {
    store = new Store<AllChosen>(NONE);
    tasks.set(task, store);
  }
  return store;
}

/** What was chosen for this question, as it is asked now: a question written again has nothing yet. */
export function chosenFor(all: AllChosen, question: QuestionView): Chosen | null {
  const chosen = all[questionKey(question)];
  const open = !question.answered || question.answered.change !== null;
  return chosen && open && chosen.mark === question.mark ? chosen : null;
}

/** `null`: nothing any more. */
export function choose(task: string, question: QuestionView, chosen: Chosen | null): void {
  const store = chosenIn(task);
  const { [questionKey(question)]: _before, ...others } = store.get();
  store.set(chosen ? { ...others, [questionKey(question)]: chosen } : others);
}

export interface Ready {
  answers: GivenAnswerBody[];
  /** Given before, and no agent has them: they leave too. */
  kept: number;
  /** The questions still without an answer. */
  left: number;
}

export function readyIn(all: AllChosen, questions: QuestionView[]): Ready {
  const ready: Ready = { answers: [], kept: 0, left: 0 };
  for (const question of questions) {
    const chosen = chosenFor(all, question);
    if (chosen) {
      const { mark, ...answer } = chosen;
      ready.answers.push({ document: question.document, question: question.id, ...answer, ...(mark === null ? {} : { mark }) });
    } else if (question.answered?.kept) ready.kept += 1;
    else if (!question.answered) ready.left += 1;
  }
  return ready;
}

/** They left: what was chosen meanwhile stays. */
export function sentFrom(task: string, before: AllChosen): void {
  const store = chosenIn(task);
  store.set(Object.fromEntries(Object.entries(store.get()).filter(([key, chosen]) => before[key] !== chosen)));
}

export function forgetAnswers(): void {
  tasks.clear();
}
