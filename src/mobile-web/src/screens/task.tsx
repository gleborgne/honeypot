// A task: its header, and its views: the summary, the thread, the agents, the points, the file.

import { useEffect, useLayoutEffect, useRef } from 'react';
import { api } from '../api/client';
import { useWords } from '../i18n/strings';
import { readTask } from '../state/last-task';
import { rowOf } from '../state/project';
import { useResource } from '../state/resource';
import { go, href, type TaskTab } from '../state/router';
import { Foot, Loaded, Screen } from '../ui/layout';
import { Composer } from './composer';
import { Points } from './points';
import { Crew } from './crew';
import { sendAnswers, SendAnswers } from './send-answers';
import { Standing } from './standing';
import { TaskActions } from './task-actions';
import { TaskFile } from './task-file';
import { Head, Progress, Tabs, waitsForYou } from './task-head';
import { Thread } from './thread';

export function Task({ id, tab }: { id: string; tab: TaskTab }) {
  const { t } = useWords();
  const task = useResource(`task:${id}`, () => api.task(id));
  const field = useRef<HTMLTextAreaElement>(null);
  const data = task.data;
  const row = data ? undefined : rowOf(id);
  // Seen when it opens, and when it is left: what came meanwhile was on screen.
  useEffect(() => {
    readTask(id);
    api.taskOpened(id);
    return () => api.taskOpened(id);
  }, [id]);
  // Each view opens from its top; the thread goes to its end by itself.
  useLayoutEffect(() => {
    if (tab !== 'thread') document.querySelector('[data-scroll]')?.scrollTo?.(0, 0);
  }, [tab]);
  const header = (
        <>
          <Head
            tone={!data ? 'quiet' : waitsForYou(data) ? 'yours' : data.tone}
            back={{ label: t('task.back'), to: '#/' }}
            above={data?.project ?? row?.project}
            title={data?.title ?? row?.title ?? ''}
            actions={data ? <TaskActions key={data.id} task={data} fresh={task.fresh} /> : null}
          >
            {data ? <Progress task={data} /> : null}
          </Head>
          <Tabs id={id} on={tab} task={data} />
        </>
  );
  const box = data?.can_write ? (
          <Composer
            scope={`task:${id}`}
            label={t('write.task')}
            images={data.accepts_images}
            // The answers first: after the message, the PC takes the questions for answered by it.
            send={async (body) => {
              await sendAnswers(id, data.questions);
              await api.taskMessage(id, body);
            }}
            field={field}
            // What was said is in the thread, and so will be the answer.
            sent={() => (tab === 'thread' ? undefined : go(href('tasks', id, 'thread')))}
          />
        ) : data ? (
          <Foot>
            <p className="note">{t('write.closed')}</p>
          </Foot>
  ) : null;
  const foot = data ? (
    <>
      <SendAnswers task={id} questions={data.questions} fresh={task.fresh} />
      {box}
    </>
  ) : null;
  if (tab === 'points') return <Points id={id} header={header} foot={foot} />;
  return (
    <Screen header={header} foot={foot}>
      {tab === 'thread' ? (
        <Conversation id={id} write={data?.can_write ? () => field.current?.focus() : null} />
      ) : (
        <Loaded key={tab} resource={task}>
          {(view) =>
            tab === 'agents' ? (
              <Crew task={view} />
            ) : tab === 'file' ? (
              <TaskFile task={view} />
            ) : (
              <Standing task={view} fresh={task.fresh} write={view.can_write ? () => field.current?.focus() : null} />
            )
          }
        </Loaded>
      )}
    </Screen>
  );
}

function Conversation({ id, write }: { id: string; write: (() => void) | null }) {
  const thread = useResource(`thread:${id}`, () => api.thread(id));
  return (
    <Loaded resource={thread}>
      {(view) => <Thread thread={view} scope={`task:${id}`} task={id} write={write} />}
    </Loaded>
  );
}
