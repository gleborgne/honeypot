// One request to answer: permission, question, review, plan or failed step.

import { useEffect, useRef, useState } from 'react';
import { answer } from '../api/answer';
import { api } from '../api/client';
import { ApiError, Unreachable } from '../api/http';
import type { BoardView } from '../api/types/BoardView';
import type { Choice } from '../api/types/Choice';
import type { RequestCard } from '../api/types/RequestCard';
import type { RequestView } from '../api/types/RequestView';
import { useWords } from '../i18n/strings';
import { draft, edit } from '../state/draft';
import { refresh, useResource } from '../state/resource';
import { go, href } from '../state/router';
import { useStore } from '../state/store';
import { confirmSpec } from '../ui/confirm-answer';
import { Button, ButtonLink, IconLink, Notice } from '../ui/controls';
import { Icon } from '../ui/icons';
import { Foot, Loaded, Screen, Title, useOnline } from '../ui/layout';
import { Markdown } from '../ui/markdown';
import { useConfirm } from '../ui/sheet';
import { failure } from './failure';
import { Permission, Plan, Question, Review } from './request-parts';

/** The order "Handle all" goes through, kept while the Board changes under it. */
let queue: string[] = [];

type Outcome = { sent: Choice } | { elsewhere: string } | null;

function place(board: BoardView | undefined, id: string) {
  const open = board?.requests.map((card) => card.id) ?? [];
  if (!queue.includes(id)) queue = open;
  const index = queue.indexOf(id);
  const next = queue.slice(index + 1).find((other) => open.includes(other)) ?? open.find((other) => other !== id);
  return { number: index + 1, total: queue.length, next };
}

function TaskLink({ card }: { card: RequestCard }) {
  const { t } = useWords();
  return (
    <a className="task-link" href={href('tasks', card.task)} aria-label={t('request.open_task', { title: card.task_title })}>
      <span className="grow">
        <strong>{card.task_title}</strong>
        <br />
        {[card.project, card.since].filter(Boolean).join(' · ')}
      </span>
      <Icon name="chevron-right" size={18} />
    </a>
  );
}

function Body({ id, view, gone, next }: { id: string; view: RequestView; gone: string | null; next: string | undefined }) {
  const words = useWords();
  const { t } = words;
  const online = useOnline();
  const { sheet, ask } = useConfirm();
  const store = draft(`request:${id}`);
  const typed = useStore(store).text;
  const [picked, setPicked] = useState(view.question?.options[0] ?? '');
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [outcome, setOutcome] = useState<Outcome>(null);
  const field = useRef<HTMLTextAreaElement>(null);

  const elsewhere = outcome && 'elsewhere' in outcome ? outcome.elsewhere : outcome ? null : gone;
  const sent = outcome && 'sent' in outcome ? outcome.sent : null;
  const open = !sent && elsewhere === null;
  const { card, permission, question, review, plan } = view;
  const wantsText = view.choices.some((choice) => choice.needs_text);
  const command = permission?.command ?? card.command;

  const send = async (choice: Choice) => {
    const text = typed.trim() || (question && choice.needs_text ? picked : '');
    if (choice.needs_text && !text) {
      setProblem(t('request.text_required'));
      field.current?.focus();
      return;
    }
    setBusy(true);
    setProblem(null);
    try {
      const done = await answer({
        choice,
        text: choice.needs_text ? text : typed,
        seen: review?.seen ?? null,
        send: (body) => api.answer(id, body),
        ask: (confirm) => ask(confirmSpec(words, choice, confirm, command)),
      });
      if (done === 'sent') {
        setOutcome({ sent: choice });
        edit(store, { text: '' });
        refresh();
      }
    } catch (error) {
      const answered = error instanceof ApiError ? error.body.answered : null;
      if (answered) setOutcome({ elsewhere: answered.sentence });
      else setProblem(failure(words, error as Error));
      // The request may have changed, or have been answered before the connection dropped.
      if (error instanceof ApiError || error instanceof Unreachable) refresh();
    } finally {
      setBusy(false);
    }
  };

  const nextLink = next ? (
    <ButtonLink tone="primary" to={href('requests', next)}>
      {t('request.next')}
    </ButtonLink>
  ) : (
    <ButtonLink tone="primary" to="#/">
      {t('request.back_to_tasks')}
    </ButtonLink>
  );

  return (
    <>
      <div className="stacked">
        <TaskLink card={card} />
        <h2 className={`big${elsewhere === null ? '' : ' muted'}`}>{card.sentence}</h2>
        {elsewhere !== null ? (
          <>
            {command ? <code className="command subtle">{command}</code> : null}
            <Notice tone="ok" icon="check">
              <strong>{elsewhere}</strong>
              <br />
              {t('request.not_sent_here')}
            </Notice>
          </>
        ) : (
          <>
            {view.text && view.text.trim() !== card.sentence.trim() ? <Markdown text={view.text} className="strong" /> : null}
            {permission ? <Permission part={permission} /> : null}
            {question ? (
              <Question
                options={question.options}
                picked={typed.trim() ? '' : picked}
                pick={(option) => {
                  setPicked(option);
                  edit(store, { text: '' });
                }}
                disabled={!open}
              />
            ) : null}
            {review ? <Review part={review} task={card.task} /> : null}
            {plan ? <Plan part={plan} /> : null}
            {wantsText && open ? (
              <label className="labelled">
                {t(question ? (question.options.length ? 'request.own_words' : 'request.your_answer') : 'request.message')}
                <textarea
                  ref={field}
                  className="field"
                  rows={question ? 3 : 2}
                  value={typed}
                  placeholder={question ? t('request.answer_placeholder') : t('request.message_placeholder')}
                  onChange={(event) => edit(store, { text: event.target.value })}
                />
              </label>
            ) : null}
          </>
        )}
      </div>
      <Foot>
        {problem ? (
          <Notice tone="danger" icon="triangle-alert">
            {problem}
          </Notice>
        ) : null}
        {sent ? (
          <>
            <p className="done" role="status">
              <Icon name="check" /> {t(`answered.${sent.kind}`)}
            </p>
            {nextLink}
          </>
        ) : elsewhere !== null ? (
          nextLink
        ) : (
          <>
            <div className="buttons">
              {view.choices.map((choice) => (
                <Button key={choice.kind} tone={choice.primary ? 'primary' : 'secondary'} disabled={!online || busy} onClick={() => void send(choice)}>
                  {choice.label}
                </Button>
              ))}
            </div>
            {!online ? <p className="note">{t('offline.no_answer')}</p> : null}
            {permission ? <p className="note">{t('request.once_only')}</p> : null}
            {review?.next ? <p className="note">{review.next}</p> : null}
          </>
        )}
      </Foot>
      {sheet}
    </>
  );
}

export function Request({ id }: { id: string }) {
  const { t } = useWords();
  const board = useResource('board', api.board);
  const request = useResource(`request:${id}`, () => api.request(id));
  const error = request.error instanceof ApiError ? request.error : null;
  const gone = error?.body.answered?.sentence ?? (error?.code === 'unknown_request' ? t('request.gone') : null);
  const { number, total, next } = place(board.data, id);

  useEffect(() => {
    document.querySelector('[data-scroll]')?.scrollTo?.(0, 0);
  }, [id]);

  return (
    <Screen
      className="request"
      header={
        <header className="queue-head">
          <IconLink icon="x" label={t('common.close')} to="#/" />
          <Title>{number > 0 ? t('request.position', { n: number, total }) : t('request.title')}</Title>
          {next ? (
            <button type="button" className="link-btn" onClick={() => go(href('requests', next), true)}>
              {t('request.skip')}
            </button>
          ) : (
            <span className="spacer" />
          )}
          {total > 1 ? (
            <div className="queue-bar" aria-hidden="true">
              {queue.map((other, index) => (
                <span key={other} className={index < number ? 'on' : ''} />
              ))}
            </div>
          ) : null}
        </header>
      }
    >
      {request.data ? (
        <Body key={id} id={id} view={request.data} gone={gone} next={next} />
      ) : gone !== null ? (
        <div className="stacked">
          <Notice tone="ok" icon="check">
            {gone}
          </Notice>
          <ButtonLink tone="primary" to={next ? href('requests', next) : '#/'}>
            {t(next ? 'request.next' : 'request.back_to_tasks')}
          </ButtonLink>
        </div>
      ) : (
        <Loaded resource={request}>{() => null}</Loaded>
      )}
    </Screen>
  );
}
