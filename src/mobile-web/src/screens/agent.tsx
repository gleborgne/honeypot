// One agent of a task: its order, what it did, what it says, and a message to it.

import { useEffect, useRef } from 'react';
import { api } from '../api/client';
import type { AgentPageView } from '../api/types/AgentPageView';
import type { AgentPlace } from '../api/types/AgentPlace';
import type { CrewRow } from '../api/types/CrewRow';
import { useWords } from '../i18n/strings';
import { useResource } from '../state/resource';
import { agentHref, go, href } from '../state/router';
import { Icon } from '../ui/icons';
import { Foot, Loaded, Screen } from '../ui/layout';
import { AgentMenu } from './agent-menu';
import { Circles } from './circles';
import { Composer } from './composer';
import { asksYou, Head } from './task-head';
import { Thread } from './thread';

/** Goes from one agent to another; the back button then leaves for the task. */
function Others({ task, crew, on }: { task: string; crew: CrewRow[]; on: AgentPlace }) {
  const { t } = useWords();
  const current = useRef<HTMLAnchorElement>(null);
  useEffect(() => {
    current.current?.scrollIntoView?.({ block: 'nearest', inline: 'center' });
  }, []);
  if (crew.length < 2) return null;
  return (
    <nav className="li-chips" aria-label={t('agent.others')}>
      {crew.map((agent) => {
        const to = agentHref(task, agent.place);
        const here = to === agentHref(task, on);
        return (
          <a
            key={to}
            ref={here ? current : undefined}
            href={to}
            aria-current={here ? 'page' : undefined}
            onClick={(event) => {
              event.preventDefault();
              if (!here) go(to, true);
            }}
          >
            {agent.circles || agent.state === 'asks' || agent.state === 'working' ? (
              <i className={`gl-dot gl-dot-${agent.circles ? 'alert' : agent.state === 'asks' ? 'yours' : 'moving'}`} />
            ) : null}
            {agent.name}
          </a>
        );
      })}
    </nav>
  );
}

/** `answer`: where the human answers what the agent asks. */
function Doing({ page: { agent }, answer }: { page: AgentPageView; answer: string | null }) {
  const { t } = useWords();
  const state = t(`agent.state.${agent.state}`);
  // An agent that waits has nothing more to say than its state.
  const line = agent.line === state ? null : agent.line;
  return (
    <div className="th-progress">
      <span className="th-words">
        <strong>{state}</strong>
        <span className="th-step">{[line, agent.when].filter(Boolean).join(' · ')}</span>
        {answer ? (
          <a className="th-open" href={answer}>
            {t('agent.answer')} <Icon name="chevron-right" size={16} />
          </a>
        ) : null}
      </span>
    </div>
  );
}

export function Agent({ id, place: { execution, agent } }: { id: string; place: AgentPlace }) {
  const { t } = useWords();
  const place = { execution, agent };
  const scope = `agent:${id}/${execution}/${agent}`;
  const page = useResource(scope, () => api.agent(id, place));
  const task = useResource(`task:${id}`, () => api.task(id)).data;
  const field = useRef<HTMLTextAreaElement>(null);
  const data = page.data;
  return (
    <Screen
      header={
        <>
          <Head yours={data?.agent.state === 'asks'} back={{ label: t('agent.back'), to: href('tasks', id, 'agents') }} above={task?.title} title={data?.agent.name ?? ''}
            actions={data ? <AgentMenu task={id} place={place} page={data} /> : null}>
            {data ? <Doing page={data} answer={data.agent.state === 'asks' && task && asksYou(task) ? href('tasks', id) : null} /> : null}
          </Head>
          {data ? <Others task={id} crew={data.crew} on={place} /> : null}
        </>
      }
      foot={
        data?.thread.can_write ? (
          <Composer
            scope={scope}
            label={t('write.agent', { name: data.agent.name })}
            images={data.thread.accepts_images}
            send={(body) => api.agentMessage(id, place, body)}
            field={field}
          />
        ) : data ? (
          <Foot>
            <p className="note">{t('agent.not_started')}</p>
          </Foot>
        ) : null
      }
    >
      <Loaded resource={page}>
        {(view) => (
          <Thread thread={view.thread} scope={scope} task={id} here={place} write={() => field.current?.focus()}>
            {view.circles ? (
              <Circles key={view.circles.alert} circles={view.circles} write={view.thread.can_write ? () => field.current?.focus() : null} />
            ) : null}
          </Thread>
        )}
      </Loaded>
    </Screen>
  );
}
