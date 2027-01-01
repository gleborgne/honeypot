// One request to answer: permission, question, review, plan or failed step.

import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { answer } from '../api/answer';
import { api } from '../api/client';
import { ApiError, mayHaveArrived, Unreachable } from '../api/http';
import type { Choice } from '../api/types/Choice';
import type { RequestCard } from '../api/types/RequestCard';
import type { RequestView } from '../api/types/RequestView';
import { useWords } from '../i18n/strings';
import { addPictures, draft, edit } from '../state/draft';
import { markAnswered, placeOf, type Place } from '../state/pass';
import { answerLost, codeChanged, mayHaveAnswered } from '../state/request-memory';
import { useBoard } from '../state/project';
import { refresh, useResource } from '../state/resource';
import { go, href, requestHref } from '../state/router';
import { useStore } from '../state/store';
import { confirmSpec } from '../ui/confirm-answer';
import { Button, ButtonLink, Notice } from '../ui/controls';
import { Icon } from '../ui/icons';
import { Foot, Loaded, Screen, useOnline } from '../ui/layout';
import { Markdown } from '../ui/markdown';
import { MAX_PICTURES, PickPictures, PictureList, readPicture } from '../ui/pictures';
import { ARM_MS, useConfirm } from '../ui/sheet';
import { failure } from './failure';
import { Report } from './logbook';
import { Explained, HandEdits, Permission, Plan, Question, Review } from './request-parts';
import { ReviewSummary } from './review';
import { CodeMoved } from './review-shared';
import { NextTurn, TurnHead } from './turn';
import { appear } from '../state/appear';

type Outcome = { sent: Choice } | { elsewhere: string } | null;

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
  next: Place['next'];
}

/**
 * The message of the corrections, opened by a first tap and sent by a second one. It starts with what
 * the reviewer wants changed, for the person to edit; left as it was, it goes away with the screen.
 */
function useCorrections(id: string, blocking: string | null) {
  const store = draft(`request:${id}`);
  const field = useRef<HTMLTextAreaElement>(null);
  const [writing, setWriting] = useState(false);
  const from = useRef(0);
  const prefilled = useRef<string | null>(null);
  const forget = () => {
    if (prefilled.current !== null && store.get().text === prefilled.current) edit(store, { text: '' });
    prefilled.current = null;
  };
  useEffect(() => forget, []);
  useLayoutEffect(() => {
    const box = field.current;
    if (!writing || !box) return;
    box.focus();
    box.setSelectionRange(box.value.length, box.value.length);
  }, [writing]);
  return {
    field,
    writing,
    open: () => {
      if (blocking && store.get().text.trim() === '') {
        prefilled.current = blocking;
        edit(store, { text: blocking });
      }
      from.current = Date.now() + ARM_MS;
      setWriting(true);
    },
    close: () => {
      if (Date.now() < from.current) return;
      forget();
      setWriting(false);
    },
    /** Two buttons take the place of the one that opened: a double tap is not a yes, nor a no. */
    armed: () => Date.now() >= from.current,
  };
}

function Body({ id, view, fresh, gone, next }: BodyProps) {
  const words = useWords();
  const { t } = words;
  const online = useOnline();
  const { sheet, ask, dismiss } = useConfirm(!online || !fresh);
  const store = draft(`request:${id}`);
  const { text: typed, images, pending } = useStore(store);
  const [picked, setPicked] = useState('');
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [outcome, setOutcome] = useState<Outcome>(null);
  const corrections = useCorrections(id, view.review?.blocking ?? null);
  const { field } = corrections;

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
  const correct = view.choices.find((choice) => choice.kind === 'request_changes' && choice.needs_text);
  const writing = corrections.writing && correct !== undefined;
  // Nothing is chosen for the person: there is an answer to send once they ticked or typed one.
  const unanswered = (choice: Choice) => question !== null && choice.needs_text && !picked && !typed.trim();

  const send = async (choice: Choice) => {
    // A ticked option is the last thing they did: typing takes the tick away.
    const text = question && choice.needs_text && picked ? picked : typed.trim();
    const pictures = review && (choice.kind === 'approve' || choice.kind === 'request_changes')
      ? images.map((picture) => picture.body)
      : [];
    if (choice === correct && !text && !pictures.length && !writing) corrections.open();
    if (choice === correct && writing && !corrections.armed()) return;
    if (choice.needs_text && !text && !pictures.length) {
      // Opened with the words of the reviewer: there is something to read, not something missing.
      if (store.get().text.trim()) return;
      setProblem(t('request.text_required'));
      field.current?.focus();
      return;
    }
    setBusy(true);
    store.set({ ...store.get(), sending: true });
    setProblem(null);
    try {
      const done = await answer({
        choice,
        text: choice.needs_text ? text : typed,
        seen,
        images: pictures,
        send: (body) => api.answer(id, body),
        ask: (confirm) => {
          asking.current = { kind: choice.kind, seen, does: does(choice) };
          return ask(confirmSpec(words, choice, confirm, command));
        },
      });
      if (done === 'sent') {
        markAnswered(id);
        setOutcome({ sent: choice });
        edit(store, { text: '', images: [] });
        refresh();
      }
    } catch (error) {
      const answered = error instanceof ApiError ? error.body.answered : null;
      if (mayHaveArrived(error)) answerLost(id);
      if (error instanceof ApiError && error.code === 'approval_message_unsent') {
        markAnswered(id);
        setOutcome({ sent: choice });
        setProblem(failure(words, error));
      } else if (answered) setOutcome({ elsewhere: answered.sentence });
      else setProblem(failure(words, error as Error));
      // The request may have changed, or have been answered before the connection dropped.
      if (error instanceof ApiError || error instanceof Unreachable) refresh();
    } finally {
      asking.current = null;
      store.set({ ...store.get(), sending: false });
      setBusy(false);
    }
  };

  const nextLink = <NextTurn next={next} />;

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
                picked={picked}
                pick={setPicked}
                disabled={!open || busy}
              />
            ) : null}
            {view.result ? <Report report={view.result} task={card.task} changes={href('requests', id, 'diff')} /> : null}
            {review ? <Review part={review} request={id} /> : null}
            {edits ? <HandEdits part={edits} /> : null}
            {plan ? <Plan part={plan} /> : null}
            {card.team ? <ButtonLink to={requestHref(card)}>{t('team.offered')}</ButtonLink> : null}
            {wantsText && open ? (
              <label ref={appear} className="labelled">
                {t(question ? (question.options.length ? 'request.own_words' : 'request.your_answer') : 'request.message')}
                <textarea
                  ref={field}
                  className="field"
                  rows={question ? 3 : 2}
                  value={typed}
                  readOnly={busy}
                  placeholder={question ? t('request.answer_placeholder') : t('request.message_placeholder')}
                  onPaste={(event) => {
                    if (!review || busy) return;
                    const files = Array.from(event.clipboardData.files).filter((file) => file.type.startsWith('image/'));
                    if (!files.length) return;
                    const available = Math.max(0, MAX_PICTURES - images.length - pending);
                    const pictures = files.slice(0, available);
                    if (pictures.length) void addPictures(store, pictures.map(readPicture), t('write.picture_failed'));
                  }}
                  onChange={(event) => {
                    setPicked('');
                    edit(store, { text: event.target.value });
                  }}
                />
                {question && picked && typed.trim() ? <span className="meta">{t('request.text_kept')}</span> : null}
              </label>
            ) : null}
            {review && wantsText && open ? (
              <>
                <PickPictures store={store} label={t('write.attach')} className="pick">
                  {t('write.attach')}
                </PickPictures>
                <PictureList store={store} />
              </>
            ) : null}
            {open ? <Explained choices={view.choices} /> : null}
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
            <p ref={appear} className="done" role="status">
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
              <CodeMoved id={id} />
            ) : null}
            {/* What follows is read before the button that starts it. */}
            {review?.next && !writing ? <p className="note">{review.next}</p> : null}
            <div className="buttons">
              {writing ? (
                <Button disabled={busy} onClick={corrections.close}>
                  {t('common.cancel')}
                </Button>
              ) : null}
              {(writing ? [correct] : view.choices).map((choice) => (
                <Button
                  key={writing ? 'send' : choice.kind}
                  tone={writing || choice.primary ? 'primary' : 'secondary'}
                  disabled={!online || !fresh || busy || pending > 0 || stale(choice) || !!choice.blocked || unanswered(choice)}
                  onClick={() => void send(choice)}
                >
                  {writing ? t('request.send_changes') : choice.label}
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
          </>
        )}
      </Foot>
      {sheet}
    </>
  );
}

export function Request({ id }: { id: string }) {
  const { t } = useWords();
  const board = useBoard();
  const request = useResource(`request:${id}`, () => api.request(id));
  const error = request.error instanceof ApiError ? request.error : null;
  const gone = error?.body.answered?.sentence ?? (error?.code === 'unknown_request' ? t('request.gone') : null);
  const place = placeOf(board.data, id);
  const { next } = place;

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
        place={place}
      />
    );
  }

  return (
    <Screen
      className="request"
      header={<TurnHead turn={id} place={place} />}
    >
      {request.data ? (
        <Body key={id} id={id} view={request.data} fresh={request.fresh} gone={gone} next={next} />
      ) : gone !== null ? (
        <div className="stacked">
          <Notice tone="ok" icon="check">
            {gone}
          </Notice>
          <NextTurn next={next} />
        </div>
      ) : (
        <Loaded resource={request}>{() => null}</Loaded>
      )}
    </Screen>
  );
}
