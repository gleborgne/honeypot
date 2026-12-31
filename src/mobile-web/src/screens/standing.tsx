// The summary of a task: what it asks, why it goes in circles, who works on it, what came last.

import { useEffect, useRef, useState, type ReactNode } from 'react';
import { api } from '../api/client';
import type { AskView } from '../api/types/AskView';
import type { MeasureView } from '../api/types/MeasureView';
import type { StandsView } from '../api/types/StandsView';
import type { TaskView } from '../api/types/TaskView';
import { useWords } from '../i18n/strings';
import { useKeptFocus } from '../state/kept-focus';
import { useResource } from '../state/resource';
import { agentHref, href } from '../state/router';
import { Measure, Sentence } from '../ui/glance';
import { Icon } from '../ui/icons';
import { AskReviewButton, ReviewBand } from './agent-review-entry';
import { Circles } from './circles';
import { CreditCard } from './credit';
import { AtWork } from './crew';
import { LatestReport } from './latest-report';
import { Report, Told } from './logbook';
import { RequestStanding } from './request-standing';
import { answersHere, QuickAnswers, SeeRequest, useShiftGuard } from './quick-answer';
import { Questions } from './questions';
import { ResumeButton } from './stopped';

/** `review`: asks an agent to read the work the human is asked to read. `second`: something else has the dark button. */
function Ask({ ask, fresh, review, second }: { ask: AskView; fresh: boolean; review: ReactNode; second: boolean }) {
  const { t } = useWords();
  const guard = useShiftGuard([ask.card.id]);
  const here = answersHere(ask.card, ask.options);
  const { command } = ask.card;
  if (second && ask.card.kind === 'review' && ask.mood === 'plain' && !here) {
    return <SeeRequest card={ask.card} tone="secondary">{review}</SeeRequest>;
  }
  return (
    <section className={`card gl-card${ask.mood === 'yours' ? ' waiting' : ''}`}>
      <div className="gl-head">
        <h2 className="gl-title lb-whole">{ask.title}</h2>
        <span className="gl-when">{ask.detail}</span>
      </div>
      <Sentence text={ask.sentence} mood="plain" whole />
      {command && !ask.sentence.includes(command) ? <code className="command">{command}</code> : null}
      {ask.card.held ? <span className="gl-small gl-alert">{ask.card.held}</span> : null}
      {here ? (
        <>
          <QuickAnswers key={ask.card.id} card={ask.card} options={ask.options} fresh={fresh} guard={guard} />
          <a className="gl-quiet" href={href('requests', ask.card.id)}>
            {t(ask.options.length > 0 ? 'task.other_answer' : 'request.see.permission')}
          </a>
        </>
      ) : (
        <SeeRequest card={ask.card} tone={ask.mood === 'yours' && !second ? 'primary' : 'secondary'}>{review}</SeeRequest>
      )}
    </section>
  );
}

/** `measure`: what the header does not say already. */
function Stands({ stands, measure }: { stands: StandsView; measure: MeasureView | null }) {
  const { t } = useWords();
  if (!stands.sentence && !measure && !stands.tests) return null;
  return (
    <section className="card gl-card">
      <div className="gl-head">
        <h2 className="gl-title">{t('task.progress')}</h2>
        <span className="gl-when">{stands.when}</span>
      </div>
      {stands.sentence ? <Sentence text={stands.sentence} mood={stands.mood} whole /> : null}
      {measure ? <Measure measure={measure} /> : null}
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

/** Nobody works on it, and nothing else on the screen says what to do. */
function Paused({ task, fresh }: { task: TaskView; fresh: boolean }) {
  const { t } = useWords();
  const guard = useShiftGuard([task.id]);
  return (
    <section className="card gl-card waiting">
      <h2 className="gl-title">{t('stopped.title')}</h2>
      <Sentence text={t('stopped.text')} mood="plain" whole />
      <ResumeButton card={{ task: task.id, execution: task.execution }} fresh={fresh} guard={guard} resumed={() => undefined} />
    </section>
  );
}

/** `write` puts the cursor in the message box; `null`: nobody reads the messages. */
export function Changes({ task, fresh }: { task: TaskView; fresh: boolean }) {
  const { t } = useWords();
  const target = useRef<HTMLDivElement>(null);
  const [first] = useState(() => ({ through: task.summary_through, lines: task.summary_changes ?? [] }));
  useEffect(() => {
    const node = target.current;
    if (!node || !fresh || !first.through || typeof IntersectionObserver === 'undefined') return;
    let visible = false;
    let sent = false;
    let timer: ReturnType<typeof setTimeout>;
    const watch = () => {
      clearTimeout(timer);
      if (visible && !document.hidden && !sent) {
        timer = setTimeout(() => {
          sent = true;
          api.summarySeen(task.id, first.through);
        }, 2000);
      }
    };
    const observer = new IntersectionObserver(([entry]) => {
      visible = !!entry?.isIntersecting;
      watch();
    });
    observer.observe(node);
    document.addEventListener('visibilitychange', watch);
    return () => {
      clearTimeout(timer);
      observer.disconnect();
      document.removeEventListener('visibilitychange', watch);
    };
  }, [first, fresh, task.id]);
  const lines = task.summary_through === first.through ? first.lines : task.summary_changes ?? [];
  return <div ref={target} style={{ minHeight: 1 }}>
    {lines.length > 0 && <section className="peek-source">
      <h3>{t('board.since_summary')}</h3>
      {lines.map((line, index) => <p key={index}>{line}</p>)}
    </section>}
  </div>;
}

export function Standing({ task, fresh, write }: { task: TaskView; fresh: boolean; write: (() => void) | null }) {
  const { t } = useWords();
  useKeptFocus();
  // Read apart, and only when there may be one: git takes its time to count the files.
  const entry = useResource(`review-entry:${task.id}`, () => api.reviewEntry(task.id), true, task.has_review_entry).data;
  const review = task.has_review_entry ? entry : null;
  // Beside the reading of the human, when that is what the card asks for.
  const beside = task.ask?.card.kind === 'review' && !answersHere(task.ask.card, task.ask.options);
  const asking = review?.ask && beside && !review.failed ? <AskReviewButton task={task.id} ask={review.ask} fresh={fresh} /> : null;
  const report = task.latest_report;
  const reading = report ? <LatestReport report={report} task={task.id} /> : null;
  const told = task.standing?.document?.name;
  // Said once: the card of the report has these words.
  const toldBefore = report != null && told === report.document;
  const result = task.result && report && task.result.document?.name === report.document
    ? { ...task.result, text: null, document: null } : task.result;
  const ask = task.ask ? <Ask ask={task.ask} fresh={fresh} review={asking} second={report?.first === true} /> : null;
  const working = task.agents.length > 0;
  const urgent = task.ask?.mood === 'yours';
  const waiting = task.questions.filter((question) => !question.answered);
  // Nothing goes on without them: before everything else.
  const first = waiting.filter((question) => question.mood === 'yours');
  const later = waiting.filter((question) => question.mood !== 'yours');
  // The header draws the bar.
  const { measure } = task.stands;
  const beyond = measure && measure.segments.length === 0 ? measure : null;
  const circling = task.agents.find((agent) => agent.circles);
  return (
    <div className="gl-list">
      {report?.first ? reading : null}
      {task.credit ? <CreditCard title={task.title} credit={task.credit} send={(body) => api.taskCredit(task.id, body)} /> : null}
      {urgent ? ask : null}
      <Questions task={task.id} questions={first} fresh={fresh} />
      <Changes key={`changes:${task.id}`} task={task} fresh={fresh} />
      {!!task.summary_details?.length && <section className="peek-source">
        <h3>{t('board.latest_recap')}</h3>
        {task.summary_details.map(([label, text], index) => <p key={index}><strong>{label}</strong> {text}</p>)}
      </section>}
      {task.can_resume && !urgent && first.length === 0 ? <Paused task={task} fresh={fresh} /> : null}
      {report?.first || working ? null : reading}
      {review ? <ReviewBand task={task.id} entry={review} beside={asking !== null} fresh={fresh} /> : null}
      {task.circles ? (
        <Circles key={`circles:${task.circles.alert}`} circles={task.circles} write={write} agent={circling ? agentHref(task.id, circling.place) : null} />
      ) : null}
      {urgent ? null : ask}
      <Questions task={task.id} questions={later} fresh={fresh} />
      {task.request_standing ? <RequestStanding key={`request:${task.id}`} task={task.id} view={task.request_standing} /> : null}
      {task.standing ? (
        <Told standing={task.standing} measure={beyond} task={task.id}
          factsOnly={toldBefore || task.standing.title === task.request_standing?.title} />
      ) : <Stands stands={task.request_standing ? { ...task.stands, sentence: null } : task.stands} measure={beyond} />}
      {working && !report?.first ? reading : null}
      {!task.request_standing && <AtWork task={task.id} agents={task.agents} />}
      {result ? <Report report={result} task={task.id} changes={href('tasks', task.id, 'diff')} /> : null}
      <Questions task={task.id} questions={task.questions.filter((question) => question.answered)} fresh={fresh} />
    </div>
  );
}
