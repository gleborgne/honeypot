// One request to answer: permission, question, review, plan or failed step.

import { useEffect, useRef, useState } from 'react';
import { answer } from '../api/answer';
import { api } from '../api/client';
import { ApiError, mayHaveArrived, Unreachable } from '../api/http';
import type { BoardView } from '../api/types/BoardView';
import type { Choice } from '../api/types/Choice';
import type { RequestCard } from '../api/types/RequestCard';
import type { RequestView } from '../api/types/RequestView';
import { useWords } from '../i18n/strings';
import { draft, edit } from '../state/draft';
import { answerLost, codeChanged, mayHaveAnswered } from '../state/request-memory';
import { refresh, useResource } from '../state/resource';
import { go, href, requestHref } from '../state/router';
import { useStore } from '../state/store';
import { confirmSpec } from '../ui/confirm-answer';
import { Button, ButtonLink, IconLink, Notice } from '../ui/controls';
import { Icon } from '../ui/icons';
import { Foot, Loaded, Screen, Title, useOnline } from '../ui/layout';
import { Markdown } from '../ui/markdown';
import { useConfirm } from '../ui/sheet';
import { failure } from './failure';
import { Report } from './logbook';
import { HandEdits, Permission, Plan, Question, Review } from './request-parts';
import { ReviewSummary } from './review';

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

interface BodyProps {
  id: string;
  view: RequestView;
  /** The view was read since the last cut. */
  fresh: boolean;
  gone: string | null;
  next: string | undefined;
}

function Body({ id, view, fresh, gone, next }: BodyProps) {
  const words = useWords();
  const { t } = words;
  const online = useOnline();
  const { sheet, ask, dismiss } = useConfirm(!online || !fresh);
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
  const { card, permission, question, review, plan, hand_edits: edits } = view;
  // The code an answer is about. An approval is about what was shown first: when the code changed
  // since, the changes are to be opened again.
  const seen = review?.seen ?? question?.seen ?? null;
  const changed = codeChanged(id, seen);
  const stale = (choice: Choice) =>
    changed && (choice.kind === 'approve' || choice.kind === 'reply' || (choice.kind === 'request_changes' && !!edits?.put_aside));
  // The held sentence is shown on its own above the buttons.
  const blocked = [...new Set(view.choices.flatMap((choice) => (choice.blocked ? [choice.blocked] : [])))].filter((why) => why !== card.held);
  const command = permission?.command ?? card.command;
  // A sheet is about what was on screen when it opened: it closes when that is no longer so.
  const asking = useRef<{ kind: Choice['kind']; seen: string | null; does: string } | null>(null);
  // What saying yes would do, as far as the screen tells it.
  const does = (choice: Choice) => JSON.stringify([choice.label, choice.confirm, command, edits]);
  useEffect(() => {
    const about = asking.current;
    if (!about) return;
    const now = view.choices.find((choice) => choice.kind === about.kind);
    const moved = gone !== null || (fresh && (!now || now.blocked || stale(now) || seen !== about.seen));
    // Nothing else on the screen says that only the consequence changed.
    const other = !moved && fresh && !!now && does(now) !== about.does;
    if (!moved && !other) return;
    asking.current = null;
    dismiss();
    if (other) setProblem(t('request.consequence_changed'));
  });
  const wantsText = view.choices.some((choice) => choice.needs_text);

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
        seen,
        send: (body) => api.answer(id, body),
        ask: (confirm) => {
          asking.current = { kind: choice.kind, seen, does: does(choice) };
          return ask(confirmSpec(words, choice, confirm, command));
        },
      });
      if (done === 'sent') {
        setOutcome({ sent: choice });
        edit(store, { text: '' });
        refresh();
      }
    } catch (error) {
      const answered = error instanceof ApiError ? error.body.answered : null;
      if (mayHaveArrived(error)) answerLost(id);
      if (answered) setOutcome({ elsewhere: answered.sentence });
      else setProblem(failure(words, error as Error));
      // The request may have changed, or have been answered before the connection dropped.
      if (error instanceof ApiError || error instanceof Unreachable) refresh();
    } finally {
      asking.current = null;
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
              {/* Only what the PC refused here is known not to have gone. */}
              {outcome && !mayHaveAnswered(id) ? (
                <>
                  <br />
                  {t('request.not_sent_here')}
                </>
              ) : null}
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
                disabled={!open || busy}
              />
            ) : null}
            {view.result ? <Report report={view.result} task={card.task} changes={href('requests', id, 'diff')} /> : null}
            {review ? <Review part={review} request={id} /> : null}
            {edits ? <HandEdits part={edits} /> : null}
            {plan ? <Plan part={plan} /> : null}
            {card.team ? <ButtonLink to={requestHref(card)}>{t('team.offered')}</ButtonLink> : null}
            {wantsText && open ? (
              <label className="labelled">
                {t(question ? (question.options.length ? 'request.own_words' : 'request.your_answer') : 'request.message')}
                <textarea
                  ref={field}
                  className="field"
                  rows={question ? 3 : 2}
                  value={typed}
                  readOnly={busy}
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
            {/* In the foot, like the other reasons of a disabled button: never scrolled away. */}
            {card.held ? (
              <Notice tone="danger" icon="clock">
                {card.held}
              </Notice>
            ) : null}
            {changed ? (
              <>
                <Notice tone="danger" icon="triangle-alert">
                  {t('request.code_changed')}
                </Notice>
                <a className="row-card" href={href('requests', id, 'diff')}>
                  <Icon name="file-text" />
                  <span className="grow">{t('task.changes')}</span>
                  <Icon name="chevron-right" size={18} />
                </a>
              </>
            ) : null}
            <div className="buttons">
              {view.choices.map((choice) => (
                <Button key={choice.kind} tone={choice.primary ? 'primary' : 'secondary'} disabled={!online || !fresh || busy || stale(choice) || !!choice.blocked} onClick={() => void send(choice)}>
                  {choice.label}
                </Button>
              ))}
            </div>
            {!online ? <p className="note">{t('offline.no_answer')}</p> : null}
            {blocked.map((why) => (
              <p key={why} className="note alert">
                {why}
              </p>
            ))}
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

  // What a team asks is answered on its own screens: here there would be no button.
  const team = request.data?.card.team && request.data.choices.length === 0 ? requestHref(request.data.card) : null;
  useEffect(() => {
    if (team !== null && gone === null) go(team, true);
  }, [team, gone]);

  // A guided review has screens of its own, in the same queue.
  if (request.data?.guided) {
    return (
      <ReviewSummary
        key={id}
        id={id}
        request={request.data}
        gone={gone}
        next={next}
        position={total > 1 && number > 0 ? t('request.position', { n: number, total }) : null}
      />
    );
  }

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
        <Body key={id} id={id} view={request.data} fresh={request.fresh} gone={gone} next={next} />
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
