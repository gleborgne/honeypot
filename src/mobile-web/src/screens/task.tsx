// A task: its header, where it stands and its thread.

import { useEffect, useRef } from 'react';
import { api } from '../api/client';
import type { ThreadView } from '../api/types/ThreadView';
import { useWords } from '../i18n/strings';
import { useResource, type Resource } from '../state/resource';
import { go, href } from '../state/router';
import { IconLink } from '../ui/controls';
import { Foot, Loaded, Screen, Title } from '../ui/layout';
import { Composer } from './composer';
import { Standing } from './standing';
import { TaskActions } from './task-actions';
import { Thread } from './thread';

function TaskThread({ id, thread }: { id: string; thread: Resource<ThreadView> }) {
  return <Loaded resource={thread}>{(view) => <Thread thread={view} scope={`task:${id}`} task={id} />}</Loaded>;
}

export function Task({ id, tab }: { id: string; tab: 'thread' | 'progress' }) {
  const { t } = useWords();
  const task = useResource(`task:${id}`, () => api.task(id));
  const thread = useResource(`thread:${id}`, () => api.thread(id));
  const field = useRef<HTMLTextAreaElement>(null);
  const data = task.data;
  // Seen when it opens, and when it is left: what came meanwhile was on screen.
  useEffect(() => {
    api.taskOpened(id);
    return () => api.taskOpened(id);
  }, [id]);
  return (
    <Screen
      header={
        <header className="task-head">
          <div className="task-head-row">
            <IconLink icon="chevron-left" label={t('task.back')} to="#/" />
            <div className="task-head-name">
              <Title>{data?.title ?? ''}</Title>
              {data?.project ? <span className="meta">{data.project}</span> : null}
            </div>
            {data ? <TaskActions task={data} fresh={task.fresh} /> : null}
          </div>
          <nav className="tabs" aria-label={t('task.views')}>
            <a href={href('tasks', id)} aria-current={tab === 'progress' ? 'page' : undefined}>
              {t('task.progress')}
            </a>
            <a href={href('tasks', id, 'thread')} aria-current={tab === 'thread' ? 'page' : undefined}>
              {t('task.thread')}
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
            field={field}
            // What was said is in the thread, and so will be the answer.
            sent={() => (tab === 'progress' ? go(href('tasks', id, 'thread')) : undefined)}
          />
        ) : data ? (
          <Foot>
            <p className="note">{t('write.closed')}</p>
          </Foot>
        ) : null
      }
    >
      {tab === 'thread' ? (
        <TaskThread id={id} thread={thread} />
      ) : (
        <Loaded resource={task}>
          {(view) => <Standing task={view} fresh={task.fresh} write={view.can_write ? () => field.current?.focus() : null} />}
        </Loaded>
      )}
    </Screen>
  );
}
