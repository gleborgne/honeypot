// The rule of the second confirmation: `confirmed` is sent only after the human said yes to the
// sheet, whether the choice asks for it or the PC does (409 `confirmation_required`).

import { ApiError } from './http';
import type { AnswerBody } from './types/AnswerBody';
import type { Choice } from './types/Choice';
import type { Confirm } from './types/Confirm';
import type { ImageBody } from './types/ImageBody';

export interface AnswerRun {
  choice: Choice;
  text?: string | null;
  seen?: string | null;
  images?: ImageBody[];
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
    ...(run.images?.length ? { images: run.images } : {}),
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

/** The human said no: nothing was sent, and nothing is to be said about it. */
export class Cancelled extends Error {}

/**
 * A start: `confirmed` is sent only after a yes, asked beforehand when the PC announced it
 * (`confirm`), or when it refuses without. `ask` gets the sentence of that refusal.
 */
export async function confirmedStart<T>(
  confirm: Confirm | null,
  ask: (confirm: Confirm | null, why: string | null) => Promise<boolean>,
  send: (confirmed: boolean) => Promise<T>,
): Promise<T> {
  if (confirm && !(await ask(confirm, null))) throw new Cancelled();
  try {
    return await send(confirm !== null);
  } catch (error) {
    if (confirm || !(error instanceof ApiError) || error.code !== 'confirmation_required') throw error;
    if (!(await ask(null, error.message || null))) throw new Cancelled();
    return send(true);
  }
}
