// Where a task stands: what it asks, why it goes in circles, how far it is, who works on it.

import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import { api } from '../api/client';
import type { AgentLine } from '../api/types/AgentLine';
import type { AskView } from '../api/types/AskView';
import type { CirclesView } from '../api/types/CirclesView';
import type { StandsView } from '../api/types/StandsView';
import type { StepState } from '../api/types/StepState';
import type { TaskView } from '../api/types/TaskView';
import { useWords } from '../i18n/strings';
import { useKeptFocus } from '../state/kept-focus';
import { refresh, useResource } from '../state/resource';
import { href } from '../state/router';
import { Button, Disc, Notice } from '../ui/controls';
import { GroupTitle, Measure, Sentence } from '../ui/glance';
import { Icon, type IconName } from '../ui/icons';
import { useOnline } from '../ui/layout';
import { Markdown } from '../ui/markdown';
import { AskReviewButton, ReviewBand } from './agent-review-entry';
import { failure } from './failure';
import { Logbook, Report, Told } from './logbook';
import { answersHere, QuickAnswers, SeeRequest, useShiftGuard } from './quick-answer';
import { Questions } from './questions';
import { Undo } from './since';

/** The alert is really hidden after that: until then, nothing was asked of the PC. */
export const HIDE_MS = 6000;
const LAST_ATTEMPTS = 3;

const STEP: Record<StepState, { icon: IconName; tone: 'ok' | 'run' | 'muted' | 'danger' }> = {
  done: { icon: 'check', tone: 'ok' },
  running: { icon: 'loader-circle', tone: 'run' },
  todo: { icon: 'circle', tone: 'muted' },
  failed: { icon: 'triangle-alert', tone: 'danger' },
};

/** `review`: asks an agent to read the work the human is asked to read. */
function Ask({ ask, fresh, review }: { ask: AskView; fresh: boolean; review: ReactNode }) {
  const { t } = useWords();
  const guard = useShiftGuard([ask.card.id]);
  const here = answersHere(ask.card, ask.options);
  const { command } = ask.card;
  return (
    <section className={`card gl-card${ask.mood === 'yours' ? ' waiting' : ''}`}>
      <div className="gl-head">
        <h2 className="gl-title">{ask.title}</h2>
        <span className="gl-when">{ask.detail}</span>
      </div>
      <Sentence text={ask.sentence} mood="plain" whole />
      {command && !ask.sentence.includes(command) ? <code className="command">{command}</code> : null}
      {ask.card.held ? <span className="gl-small gl-alert">{ask.card.held}</span> : null}
      {here ? (
        <>
          <QuickAnswers key={ask.card.id} card={ask.card} options={ask.options} fresh={fresh} guard={guard} />
          <a className="gl-quiet" href={href('requests', ask.card.id)}>
            {t(ask.options.length > 0 ? 'task.other_answer' : 'task.see_request')}
          </a>
        </>
      ) : (
        <SeeRequest card={ask.card}>{review}</SeeRequest>
      )}
    </section>
  );
}

/** Hides an alert, with a few seconds to change one's mind. Leaving the page does not lose it. */
function useHiding(alert: string) {
  const words = useWords();
  const [hiding, setHiding] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const waiting = useRef<{ timer: ReturnType<typeof setTimeout>; send: () => void } | null>(null);
  const cancel = useCallback(() => {
    clearTimeout(waiting.current?.timer);
    waiting.current = null;
    setHiding(false);
  }, []);
  const hide = () => {
    const send = () => {
      clearTimeout(waiting.current?.timer);
      waiting.current = null;
      api.hideAlert(alert).then(refresh, (error: Error) => {
        setHiding(false);
        setProblem(failure(words, error));
      });
    };
    setProblem(null);
    setHiding(true);
    waiting.current = { timer: setTimeout(send, HIDE_MS), send };
  };
  useEffect(() => {
    const flush = () => waiting.current?.send();
    addEventListener('pagehide', flush);
    return () => {
      removeEventListener('pagehide', flush);
      flush();
    };
  }, []);
  return { hiding, problem, hide, cancel };
}

function Circles({ circles, write }: { circles: CirclesView; write: (() => void) | null }) {
  const { t } = useWords();
  const online = useOnline();
  const [all, setAll] = useState(false);
  const { hiding, problem, hide, cancel } = useHiding(circles.alert);
  const count = circles.attempts.length;
  if (hiding) {
    return (
      <section className="card">
        <Undo text={t('task.alert_hidden')} undo={cancel} />
      </section>
    );
  }
  return (
    <section className="card gl-card">
      <div className="gl-head gl-alert">
        <Icon name="refresh-cw-off" size={16} />
        <h2 className="gl-title">{circles.title}</h2>
      </div>
      <p>{circles.reason}</p>
      <div>
        <ul>
          {circles.attempts.slice(0, all ? count : LAST_ATTEMPTS).map((attempt, index) => (
            <li className="gl-try" key={index}>
              <span className="gl-num">{attempt.time}</span>
              <span className="gl-alert">
                <Icon name="circle-x" size={16} />
              </span>
              <span>{attempt.line}</span>
            </li>
          ))}
        </ul>
        {count > LAST_ATTEMPTS ? (
          <button type="button" className="gl-link" aria-expanded={all} onClick={() => setAll(!all)}>
            {all ? t('task.less_attempts') : t('task.see_attempts', { count })}
          </button>
        ) : null}
      </div>
      {problem ? (
        <Notice tone="danger" icon="triangle-alert">
          {problem}
        </Notice>
      ) : null}
      {write ? (
        <Button disabled={!online} onClick={write}>
          {t('task.write_agent')}
        </Button>
      ) : null}
      <button type="button" className="gl-quiet" disabled={!online} onClick={hide}>
        {t('task.hide_alert')}
      </button>
    </section>
  );
}

function Stands({ stands }: { stands: StandsView }) {
  const { t } = useWords();
  if (!stands.sentence && !stands.measure && !stands.tests) return null;
  return (
    <section className="card gl-card">
      <div className="gl-head">
        <h2 className="gl-title">{t('task.progress')}</h2>
        <span className="gl-when">{stands.when}</span>
      </div>
      {stands.sentence ? <Sentence text={stands.sentence} mood={stands.mood} whole /> : null}
      {stands.measure ? <Measure measure={stands.measure} /> : null}
      {stands.tests ? (
        <span className="gl-chips">
          <span className={stands.tests_failed ? 'gl-mood-alert' : undefined}>
            <Icon name={stands.tests_failed ? 'circle-x' : 'circle-check'} size={14} />
            {stands.tests}
          </span>
        </span>
      ) : null}
    </section>
  );
}

function AtWork({ agents }: { agents: AgentLine[] }) {
  const { t } = useWords();
  if (agents.length === 0) return null;
  // Those that wait for another one are listed, not counted: the Board counts the same way.
  const working = agents.filter((agent) => agent.working).length;
  return (
    <section className="gl-list">
      <GroupTitle title={t('task.at_work')} count={working} />
      <ul className="card gl-rows">
        {agents.map((agent) => (
          <li key={agent.name}>
            {agent.circles ? (
              <span className="gl-alert">
                <Icon name="refresh-cw-off" size={16} />
              </span>
            ) : agent.working ? (
              <span className="gl-run">
                <Icon name="loader-circle" size={16} />
              </span>
            ) : (
              <span className="gl-wait">
                <Icon name="clock" size={16} />
              </span>
            )}
            <span className="gl-name">{agent.name}</span>
            <span className="gl-does">{agent.does}</span>
          </li>
        ))}
      </ul>
    </section>
  );
}

/** Read apart: git takes its time, and the rest of the task does not wait for it. */
function Branches({ id }: { id: string }) {
  const text = useResource(`branches:${id}`, () => api.branches(id)).data?.text;
  if (!text) return null;
  return (
    <p className="with-icon subtle">
      <Icon name="git-branch" size={18} />
      <span>{text}</span>
    </p>
  );
}

/** `write` puts the cursor in the message box; `null`: nobody reads the messages. */
export function Standing({ task, fresh, write }: { task: TaskView; fresh: boolean; write: (() => void) | null }) {
  const { t } = useWords();
  useKeptFocus();
  const review = task.agent_review;
  // Beside the reading of the human, when that is what the card asks for.
  const beside = task.ask?.card.kind === 'review' && !answersHere(task.ask.card, task.ask.options);
  const asking = review?.ask && beside && !review.failed ? <AskReviewButton task={task.id} ask={review.ask} fresh={fresh} /> : null;
  const ask = task.ask ? <Ask ask={task.ask} fresh={fresh} review={asking} /> : null;
  const urgent = task.ask?.mood === 'yours';
  const waiting = task.questions.filter((question) => !question.answered);
  // Nothing goes on without them: before everything else.
  const first = waiting.filter((question) => question.mood === 'yours');
  const later = waiting.filter((question) => question.mood !== 'yours');
  return (
    <div className="gl-list">
      {urgent ? ask : null}
      <Questions task={task.id} questions={first} fresh={fresh} />
      {review ? <ReviewBand task={task.id} entry={review} beside={asking !== null} fresh={fresh} /> : null}
      {task.circles ? <Circles key={task.circles.alert} circles={task.circles} write={write} /> : null}
      {task.standing ? <Told standing={task.standing} measure={task.stands.measure} task={task.id} /> : <Stands stands={task.stands} />}
      {task.result ? <Report report={task.result} task={task.id} changes={href('tasks', task.id, 'diff')} /> : null}
      {urgent ? null : ask}
      <Questions task={task.id} questions={later} fresh={fresh} />
      <Questions task={task.id} questions={task.questions.filter((question) => question.answered)} fresh={fresh} />
      {task.team && task.ask?.card.team !== 'team' && task.ask?.card.team !== 'offer' ? (
        <a className="row-card" href={href('tasks', task.id, 'team')}>
          <Icon name="users" />
          <span className="stack grow">
            <span>{task.team.title}</span>
            {task.team.detail ? <span className="subtle">{task.team.detail}</span> : null}
          </span>
          <Icon name="chevron-right" size={18} />
        </a>
      ) : null}
      <AtWork agents={task.agents} />
      {task.logbook ? <Logbook log={task.logbook} task={task.id} /> : null}
      {task.steps.length > 0 ? (
        <section className="gl-list">
          <GroupTitle title={t('task.steps')} />
          <ul className="steps">
            {task.steps.map((step, index) => (
              <li key={index} className={`step-${step.state}`}>
                <Disc icon={STEP[step.state].icon} tone={STEP[step.state].tone} small />
                <span>
                  <span className="sr-only">{t(`step.${step.state}`)}: </span>
                  {step.title}
                  {step.detail ? <span className="detail">{step.detail}</span> : null}
                </span>
              </li>
            ))}
          </ul>
        </section>
      ) : null}
      {task.documents.length > 0 ? (
        <section className="gl-list">
          <GroupTitle title={t('task.documents')} count={task.documents.length} />
          {task.documents.map((document) => (
            <a className="row-card" key={document.name} href={href('tasks', task.id, 'documents', document.name)}>
              <Icon name="file-text" />
              <span className="grow">{document.title}</span>
              <Icon name="chevron-right" size={18} />
            </a>
          ))}
        </section>
      ) : null}
      {task.points ? (
        <a className="row-card" href={href('tasks', task.id, 'points')}>
          <Icon name="list-checks" />
          <span className="stack grow">
            <span>{task.points.title}</span>
            <span className="subtle">{task.points.detail}</span>
          </span>
          <Icon name="chevron-right" size={18} />
        </a>
      ) : null}
      <a className="row-card" href={href('tasks', task.id, 'diff')}>
        <Icon name="file-pen" />
        <span className="grow">{t('task.changes')}</span>
        <Icon name="chevron-right" size={18} />
      </a>
      <Branches id={task.id} />
      {task.description ? (
        <section className="gl-list">
          <GroupTitle title={t('task.description')} />
          <Markdown text={task.description} />
          {task.project ? <span className="gl-small">{task.project}</span> : null}
        </section>
      ) : task.project ? (
        <span className="gl-small">{task.project}</span>
      ) : null}
    </div>
  );
}
