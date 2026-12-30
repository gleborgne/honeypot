// The header of a task and of an agent: what it is, how far it is, and the steps on demand.

import { useId, useState, type ReactNode } from 'react';
import type { HeadToneView } from '../api/types/HeadToneView';
import type { StepState } from '../api/types/StepState';
import type { TaskView } from '../api/types/TaskView';
import { useWords } from '../i18n/strings';
import { href, type TaskTab } from '../state/router';
import { IconLink } from '../ui/controls';
import { Icon, type IconName } from '../ui/icons';
import { Title } from '../ui/layout';
import { Sheet } from '../ui/sheet';

/** More steps than this do not keep a gap between their pieces. */
const MANY = 20;

/** What each state shows instead of the number of the step. */
const STEP: Partial<Record<StepState, IconName>> = {
  done: 'check',
  waiting: 'hand',
  stopped: 'pause',
  failed: 'triangle-alert',
};

/** `yours`: yellow, it waits for the human. `going`: blue, it goes on alone. */
export function Head({ tone, back, above, title, actions, children }: {
  tone: HeadToneView;
  back: { label: string; to: string };
  above: ReactNode;
  title: string;
  actions?: ReactNode;
  children?: ReactNode;
}) {
  const [whole, setWhole] = useState(false);
  return (
    <header className={`th th-${tone}`}>
      <div className="th-top">
        <IconLink icon="chevron-left" label={back.label} to={back.to} />
        <div className="th-name">
          <span className="th-above">{above}</span>
          <Title className="th-title">
            {/* One line, so that the header stays small; a tap shows it whole. */}
            <button type="button" aria-expanded={whole} onClick={() => setWhole(!whole)}>
              {title}
            </button>
          </Title>
        </div>
        {actions}
      </div>
      {children}
    </header>
  );
}

/** It asks something, or it stopped and nobody else starts it again. */
export function waitsForYou(task: TaskView): boolean {
  return task.can_resume || task.ask?.mood === 'yours' || task.questions.some((question) => question.mood === 'yours' && !question.answered);
}

/** Its summary holds something to answer, even when the work goes on meanwhile. */
export function asksYou(task: TaskView): boolean {
  return task.ask !== null || task.questions.some((question) => !question.answered);
}

function Bar({ pieces }: { pieces: string[] }) {
  return (
    <span className={`th-bar${pieces.length > MANY ? ' th-many' : ''}`} aria-hidden="true">
      {pieces.map((piece, index) => (
        <i key={index} className={`th-${piece}`} />
      ))}
    </span>
  );
}

function Steps({ task, onClose }: { task: TaskView; onClose: () => void }) {
  const { t } = useWords();
  const title = useId();
  return (
    <Sheet labelledBy={title} onClose={onClose}>
      <h2 id={title} className="sheet-title">
        {task.now?.words}
      </h2>
      <ol className="steps">
        {task.steps.map((step, index) => {
          const icon = STEP[step.state];
          return (
            <li key={index} className={`step-${step.state}`}>
              <span className="step-sign" aria-hidden="true">
                {icon ? <Icon name={icon} size={16} /> : index + 1}
              </span>
              <span className="step-name">
                <span className="sr-only">{t(`step.${step.state}`)}: </span>
                {step.title}
                {step.detail ? <span className="detail">{step.detail}</span> : null}
              </span>
            </li>
          );
        })}
      </ol>
      {/* What the bar does not draw: steps added on the way, other plans. */}
      {task.stands.measure ? (
        <p className="gl-small">{[task.stands.measure.words, ...task.stands.measure.others].join(' · ')}</p>
      ) : null}
      <button type="button" className="btn btn-secondary" data-first onClick={onClose}>
        {t('common.close')}
      </button>
    </Sheet>
  );
}

/** How far the task is. The bar opens the list of the steps. */
export function Progress({ task }: { task: TaskView }) {
  const { t } = useWords();
  const [open, setOpen] = useState(false);
  const { now } = task;
  const { measure } = task.stands;
  const yours = waitsForYou(task);
  if (!now) {
    return measure || yours ? (
      <div className="th-progress">
        <span className="th-words">
          {yours ? <strong>{t('task.waits')}</strong> : null}
          <span className="th-step">{measure?.words}</span>
        </span>
        {measure && measure.segments.length > 0 ? <Bar pieces={measure.segments} /> : null}
      </div>
    ) : null;
  }
  return (
    <>
      <button type="button" className="th-progress" aria-haspopup="dialog" onClick={() => setOpen(true)}>
        <span className="th-words">
          <strong>{yours ? t('task.waits') : now.words}</strong>
          <span className="th-step">{yours ? now.words : now.name}</span>
          <span className="th-open">
            <span className="sr-only">{t('task.steps')}</span> <Icon name="chevron-down" size={16} />
          </span>
        </span>
        <Bar pieces={task.steps.map((step) => step.state)} />
      </button>
      {open ? <Steps task={task} onClose={() => setOpen(false)} /> : null}
    </>
  );
}

export function Tabs({ id, on, task }: { id: string; on: TaskTab; task: TaskView | undefined }) {
  const { t } = useWords();
  const working = task?.crew.find((section) => section.kind === 'working');
  const tabs = [
    { tab: 'summary', to: href('tasks', id), label: t('task.summary') },
    { tab: 'thread', to: href('tasks', id, 'thread'), label: t('task.thread') },
    { tab: 'agents', to: href('tasks', id, 'agents'), label: t('task.crew') },
    { tab: 'points', to: href('tasks', id, 'points'), label: task?.points?.title ?? t('task.points') },
    { tab: 'file', to: href('tasks', id, 'file'), label: t('task.file') },
  ] as const satisfies readonly { tab: TaskTab; to: string; label: string }[];
  return (
    <nav className="tabs" aria-label={t('task.views')}>
      {tabs.map(({ tab, to, label }) => (
        <a key={tab} href={to} aria-current={tab === on ? 'page' : undefined}>
          {label}
          {tab === 'agents' && working ? (
            <>
              <span className="tab-count" aria-hidden="true">
                {working.agents.length}
              </span>
              <span className="sr-only">
                , {working.title}: {working.agents.length}
              </span>
            </>
          ) : null}
          {tab === 'points' && task?.points && task.points.to_check > 0 ? (
            <>
              <span className="tab-count tab-yours" aria-hidden="true">
                {task.points.to_check}
              </span>
              <span className="sr-only">, {task.points.detail}</span>
            </>
          ) : null}
          {tab === 'summary' && on !== 'summary' && task && waitsForYou(task) ? (
            <>
              <span className="tab-dot" />
              <span className="sr-only">, {t('nav.waiting')}</span>
            </>
          ) : null}
        </a>
      ))}
    </nav>
  );
}
