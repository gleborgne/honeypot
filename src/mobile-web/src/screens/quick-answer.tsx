// An answer given from a card, without opening the request: a harmless permission, or one of the
// few short answers of a question.

import { useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { answer } from '../api/answer';
import { api } from '../api/client';
import { ApiError, mayHaveArrived } from '../api/http';
import type { Choice } from '../api/types/Choice';
import type { RequestCard } from '../api/types/RequestCard';
import { useWords } from '../i18n/strings';
import { answerLost } from '../state/request-memory';
import { refresh } from '../state/resource';
import { requestHref } from '../state/router';
import { confirmSpec } from '../ui/confirm-answer';
import { Button, ButtonLink, Notice, type Tone } from '../ui/controls';
import { useOnline } from '../ui/layout';
import { ARM_MS, useConfirm } from '../ui/sheet';
import { failure } from './failure';

export interface Guard {
  /** Whether a tap on a quick answer counts. */
  open(): boolean;
}

/**
 * A card answered leaves the screen, and the next one slides under the same finger: right after the
 * cards moved, a tap is taken for the second of a double tap. Shared by all the cards, since the one
 * that was tapped is gone.
 */
export function useShiftGuard(ids: string[]): Guard {
  const order = ids.join('\n');
  const before = useRef(order);
  const quietUntil = useRef(0);
  useLayoutEffect(() => {
    if (before.current === order) return;
    before.current = order;
    quietUntil.current = Date.now() + ARM_MS;
  }, [order]);
  return useMemo(() => ({ open: () => Date.now() >= quietUntil.current }), []);
}

export function answersHere(card: RequestCard, options: string[] = []): boolean {
  return options.length > 0 || (card.quick && card.kind === 'permission');
}

/** To where the request is answered. Nothing can be answered while the PC is lost: it stops too. */
export function SeeRequest({ card, tone = 'secondary', children }: { card: RequestCard; tone?: Tone; children?: ReactNode }) {
  const { t } = useWords();
  const online = useOnline();
  const label = t(`request.see.${card.team ? 'permission' : card.kind}`);
  return (
    <div className={`buttons gl-buttons${children ? ' tm-beside' : ''}`}>
      {online ? (
        <ButtonLink tone={tone} to={requestHref(card)}>
          {label}
        </ButtonLink>
      ) : (
        <Button tone={tone} disabled>
          {label}
        </Button>
      )}
      {children}
    </div>
  );
}

/**
 * `options` empty: a permission, whose usual answer is the dark button. The answers of a question are
 * all light: nobody recommends one.
 */
export function QuickAnswers({ card, options = [], fresh, guard }: { card: RequestCard; options?: string[]; fresh: boolean; guard: Guard }) {
  const words = useWords();
  const { t } = words;
  const online = useOnline();
  const { sheet, ask } = useConfirm(!online || !fresh);
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<{ tone: 'ok' | 'danger'; text: string } | null>(null);

  const plain = { explains: null, blocked: null, needs_text: false, confirm: null };
  const choices: (Choice & { text?: string })[] = options.length
    ? options.map((text) => ({ ...plain, kind: 'reply', label: text, text, primary: false }))
    : (['allow', 'deny'] as const).map((kind) => ({ ...plain, kind, label: t(`request.${kind}`), primary: kind === 'allow' }));

  const send = async (choice: Choice, text?: string) => {
    if (!guard.open()) return;
    setBusy(true);
    setSaid(null);
    try {
      const done = await answer({
        choice,
        text: text ?? null,
        send: (body) => api.answer(card.id, body),
        ask: (confirm) => ask(confirmSpec(words, choice, confirm, card.command)),
      });
      if (done === 'sent') {
        setSaid({ tone: 'ok', text: t(`answered.${choice.kind}`) });
        refresh();
      }
    } catch (error) {
      // The screen of the request is not to say later that this answer did not go.
      if (mayHaveArrived(error)) answerLost(card.id);
      const elsewhere = error instanceof ApiError ? error.body.answered?.sentence : undefined;
      setSaid({ tone: 'danger', text: elsewhere ?? failure(words, error as Error) });
      refresh();
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      {said ? (
        <Notice tone={said.tone} icon={said.tone === 'ok' ? 'check' : 'triangle-alert'}>
          {said.text}
        </Notice>
      ) : null}
      {said?.tone === 'ok' ? null : (
        <div className="buttons gl-buttons">
          {choices.map(({ text, ...choice }) => (
            <Button
              key={text ?? choice.kind}
              tone={choice.primary ? 'primary' : 'secondary'}
              disabled={!online || !fresh || busy}
              onClick={() => void send(choice, text)}
            >
              {choice.label}
            </Button>
          ))}
        </div>
      )}
      {sheet}
    </>
  );
}
