// The review by an agent where it is not the subject: on the page of the task, and as an option of a
// new task.

import { useId } from 'react';
import { api } from '../api/client';
import type { ReviewAskView } from '../api/types/ReviewAskView';
import type { ReviewAtLaunchView } from '../api/types/ReviewAtLaunchView';
import type { ReviewEntryView } from '../api/types/ReviewEntryView';
import type { ReviewRunningView } from '../api/types/ReviewRunningView';
import { useWords } from '../i18n/strings';
import { href } from '../state/router';
import { Button, ButtonLink, IconButton } from '../ui/controls';
import { Icon } from '../ui/icons';
import { useOnline } from '../ui/layout';
import { useActing, type Acting } from './acting';
import { useSaid } from './points-parts';

/** Starts the one that failed again, as it was. */
export function reviewAgain(acting: Acting, task: string, ask: ReviewAskView): void {
  const { again, readers } = ask;
  if (!again) return;
  void acting.act({
    what: ['review', again, readers],
    label: ask.label,
    send: (key) => api.startReview(task, { key, readers, scope: again, instructions: null }),
  });
}

/** "Ask for a review": opens its form. */
export function AskReviewButton({ task, ask, fresh }: { task: string; ask: ReviewAskView; fresh: boolean }) {
  const online = useOnline();
  // One that failed starts again from its own card.
  if (ask.again) return null;
  if (ask.problem || !online || !fresh) return <Button disabled>{ask.label}</Button>;
  return <ButtonLink to={href('tasks', task, 'review', 'ask')}>{ask.label}</ButtonLink>;
}

/** "Review in progress · Reviewer, 3 min", and its stop. */
export function ReviewBar({ task, running, acting, open }: { task: string; running: ReviewRunningView; acting: Acting; open: boolean }) {
  const stop = () =>
    void acting.act({
      what: ['stop', running.review],
      label: running.stop,
      send: (key) => api.stopReview(task, { key, review: running.review }),
    });
  return (
    <div className="card tm-bar">
      <span className="gl-run">
        <Icon name="loader-circle" size={18} />
      </span>
      {open ? (
        <a className="grow" href={href('tasks', task, 'review')}>
          {running.text}
        </a>
      ) : (
        <span className="grow">{running.text}</span>
      )}
      <IconButton icon="square" label={running.stop} disabled={acting.blocked} onClick={stop} />
    </div>
  );
}

/** `beside`: the button that asks for one is already on the card of what waits for the human. */
export function ReviewBand({ task, entry, beside, fresh }: { task: string; entry: ReviewEntryView; beside: boolean; fresh: boolean }) {
  const { t } = useWords();
  const acting = useActing(task, fresh);
  const said = useSaid(task);
  const { ask } = entry;
  return (
    <>
      {entry.running ? <ReviewBar task={task} running={entry.running} acting={acting} open /> : null}
      {entry.failed ? (
        <section className="card gl-card">
          <div className="tm-line">
            <span className="gl-alert">
              <Icon name="circle-x" size={18} />
            </span>
            <p className="grow">{entry.failed}</p>
          </div>
          {ask?.again ? (
            <Button disabled={acting.blocked || ask.problem !== null} onClick={() => reviewAgain(acting, task, ask)}>
              {ask.label}
            </Button>
          ) : null}
        </section>
      ) : null}
      {entry.opinion ? (
        <a className="row-card" href={href('tasks', task, 'review')}>
          <Icon name="bot" />
          <span className="stack grow">
            <span>{t('agent_review.title')}</span>
            <span className="subtle">{entry.opinion}</span>
          </span>
          <Icon name="chevron-right" size={18} />
        </a>
      ) : null}
      {ask && (!beside || entry.failed) ? <AskReviewButton task={task} ask={ask} fresh={fresh} /> : null}
      {ask?.problem ? <p className="tm-meta">{ask.problem}</p> : null}
      {acting.notice}
      {said}
    </>
  );
}

/** "Ask for a review at the end", and what it costs once ticked. */
export function ReviewAtLaunch({ view, on, disabled, set }: { view: ReviewAtLaunchView; on: boolean; disabled: boolean; set: (on: boolean) => void }) {
  const about = useId();
  const off = disabled || view.problem !== null;
  return (
    <div className="card tm-launch">
      <label className={`tm-check${off ? ' tm-off' : ''}`}>
        <span className="pt-box">
          <input type="checkbox" checked={on} disabled={off} aria-describedby={about} onChange={(event) => set(event.target.checked)} />
          <span aria-hidden="true">{on ? <Icon name="check" size={14} /> : null}</span>
        </span>
        <span className="tm-name">{view.label}</span>
      </label>
      <div id={about} className="tm-under">
        {view.problem ? <span className="tm-meta alert">{view.problem}</span> : null}
        <span className="tm-meta">{view.detail}</span>
        {on && view.model ? <span className="tm-meta">{view.model}</span> : null}
        {on && view.cost ? <span className="tm-meta">{view.cost}</span> : null}
        {on && view.fallback ? <span className="tm-meta">{view.fallback}</span> : null}
      </div>
    </div>
  );
}
