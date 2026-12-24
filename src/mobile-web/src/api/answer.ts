// The rule of the second confirmation: `confirmed` is sent only after the human said yes to the
// sheet, whether the choice asks for it or the PC does (409 `confirmation_required`).

import { ApiError } from './http';
import type { AnswerBody } from './types/AnswerBody';
import type { Choice } from './types/Choice';
import type { Confirm } from './types/Confirm';

export interface AnswerRun {
  choice: Choice;
  text?: string | null;
  seen?: string | null;
  send(body: AnswerBody): Promise<void>;
  /** Shows the sheet. `null`: the PC asks, and the page has to word it. */
  ask(confirm: Confirm | null): Promise<boolean>;
}

export async function answer(run: AnswerRun): Promise<'sent' | 'cancelled'> {
  const { choice } = run;
  let confirmed = false;
  if (choice.confirm) {
    if (!(await run.ask(choice.confirm))) return 'cancelled';
    confirmed = true;
  }
  const body = (): AnswerBody => ({
    kind: choice.kind,
    text: run.text?.trim() || null,
    seen: run.seen ?? null,
    confirmed,
  });
  try {
    await run.send(body());
  } catch (error) {
    if (confirmed || !(error instanceof ApiError) || error.code !== 'confirmation_required') throw error;
    if (!(await run.ask(null))) return 'cancelled';
    confirmed = true;
    await run.send(body());
  }
  return 'sent';
}
