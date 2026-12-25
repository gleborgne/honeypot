// A task: its header, its thread and where it stands.

import { api } from '../api/client';
import type { StepState } from '../api/types/StepState';
import type { TaskView } from '../api/types/TaskView';
import type { ThreadView } from '../api/types/ThreadView';
import { useWords } from '../i18n/strings';
import { useResource, type Resource } from '../state/resource';
import { href } from '../state/router';
import { Disc, IconLink, Progress } from '../ui/controls';
import { Icon, type IconName } from '../ui/icons';
import { Foot, Loaded, Screen, Title } from '../ui/layout';
import { Markdown } from '../ui/markdown';
import { Composer } from './composer';
import { TaskActions } from './task-actions';
import { Thread } from './thread';

const STEP: Record<StepState, { icon: IconName; tone: 'ok' | 'run' | 'muted' | 'danger' }> = {
  done: { icon: 'check', tone: 'ok' },
  running: { icon: 'loader-circle', tone: 'run' },
  todo: { icon: 'circle', tone: 'muted' },
  failed: { icon: 'triangle-alert', tone: 'danger' },
};

/** Read apart: git takes its time, and the rest of the task does not wait for it. */
function Branches({ id }: { id: string }) {
  const { t } = useWords();
  const text = useResource(`branches:${id}`, () => api.branches(id)).data?.text;
  if (!text) return null;
  return (
    <p className="with-icon subtle">
      <Icon name="git-branch" size={18} />
      <span>
        {text}. {t('task.branches_note')}
      </span>
    </p>
  );
}

function Standing({ task }: { task: TaskView }) {
  const { t } = useWords();
  return (
    <div className="stacked">
      {task.request ? (
        <a className="card waiting wait-card" href={href('requests', task.request)}>
          <Disc icon="hand" tone="accent" />
          <strong className="grow">{t('task.waits_for_you')}</strong>
          <Icon name="chevron-right" />
        </a>
      ) : null}
      {task.steps.length > 0 ? (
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
      ) : null}
      {task.agents.length > 0 ? (
        <section className="section">
          <h2 className="group-title">{t('task.agents')}</h2>
          <ul className="card rows">
            {task.agents.map((agent) => (
              <li key={agent.name}>
                <span className="grow">
                  <code>{agent.name}</code>
                  <span className="subtle">{agent.doing}</span>
                </span>
                <span className="meta">{agent.since}</span>
              </li>
            ))}
          </ul>
        </section>
      ) : null}
      {task.documents.length > 0 ? (
        <section className="section">
          <h2 className="group-title">{t('task.documents')}</h2>
          {task.documents.map((document) => (
            <a className="row-card" key={document.name} href={href('tasks', task.id, 'documents', document.name)}>
              <Icon name="file-text" />
              <span className="grow">{document.title}</span>
              <Icon name="chevron-right" size={18} />
            </a>
          ))}
        </section>
      ) : null}
      <a className="row-card" href={href('tasks', task.id, 'diff')}>
        <Icon name="file-text" />
        <span className="grow">{t('task.changes')}</span>
        <Icon name="chevron-right" size={18} />
      </a>
      <Branches id={task.id} />
      {task.description ? (
        <section className="section">
          <h2 className="group-title">{t('task.description')}</h2>
          <Markdown text={task.description} />
        </section>
      ) : null}
    </div>
  );
}

function TaskThread({ id, thread }: { id: string; thread: Resource<ThreadView> }) {
  return <Loaded resource={thread}>{(view) => <Thread thread={view} scope={`task:${id}`} task={id} />}</Loaded>;
}

export function Task({ id, tab }: { id: string; tab: 'thread' | 'progress' }) {
  const { t } = useWords();
  const task = useResource(`task:${id}`, () => api.task(id));
  const thread = useResource(`thread:${id}`, () => api.thread(id));
  const data = task.data;
  return (
    <Screen
      header={
        <header className="task-head">
          <div className="task-head-row">
            <IconLink icon="chevron-left" label={t('task.back')} to="#/" />
            <div className="grow">
              <Title>{data?.title ?? ''}</Title>
              <span className="meta one-line">
                {data?.project ? (
                  <>
                    <code>{data.project}</code> ·{' '}
                  </>
                ) : null}
                {data?.state}
              </span>
            </div>
            {data ? <TaskActions task={data} fresh={task.fresh} /> : null}
          </div>
          {data && (data.done !== null || data.progress) ? (
            <div className="task-progress">
              {data.done === null ? null : <Progress done={data.done} label={data.title} />}
              <span className="meta">{data.progress}</span>
            </div>
          ) : null}
          <nav className="tabs" aria-label={t('task.views')}>
            <a href={href('tasks', id)} aria-current={tab === 'thread' ? 'page' : undefined}>
              {t('task.thread')}
            </a>
            <a href={href('tasks', id, 'progress')} aria-current={tab === 'progress' ? 'page' : undefined}>
              {t('task.progress')}
            </a>
          </nav>
        </header>
      }
      foot={
        data?.can_write ? (
          <Composer
            scope={`task:${id}`}
            label={t('write.task')}
            images={thread.data?.accepts_images ?? false}
            send={(body) => api.taskMessage(id, body)}
          />
        ) : data ? (
          <Foot>
            <p className="note">{t('write.closed')}</p>
          </Foot>
        ) : null
      }
    >
      {tab === 'thread' ? <TaskThread id={id} thread={thread} /> : <Loaded resource={task}>{(view) => <Standing task={view} />}</Loaded>}
    </Screen>
  );
}
