// One agent of a task: its order, what it did, what it says, and a message to it.

import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import type { ReadTiming } from '../api/http';
import { api } from '../api/client';
import type { AgentPageView } from '../api/types/AgentPageView';
import type { AgentPlace } from '../api/types/AgentPlace';
import type { CrewRow } from '../api/types/CrewRow';
import { useWords } from '../i18n/strings';
import { useResource } from '../state/resource';
import { agentClick, agentHref, go, href } from '../state/router';
import { Icon } from '../ui/icons';
import { Foot, Loaded, Screen } from '../ui/layout';
import { AgentMenu } from './agent-menu';
import { Circles } from './circles';
import { Composer } from './composer';
import { sendAnswers } from './send-answers';
import { asksYou, Head } from './task-head';
import { Thread } from './thread';

/** Goes from one agent to another; the back button then leaves for the task. */
function Others({ task, crew, on }: { task: string; crew: CrewRow[]; on: AgentPlace }) {
  const { t } = useWords();
  const current = useRef<HTMLAnchorElement>(null);
  useEffect(() => {
    current.current?.scrollIntoView?.({ block: 'nearest', inline: 'center' });
  }, [crew.length]);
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
  const [history, setHistory] = useState(false);
  const [painted, setPainted] = useState(false);
  const [start] = useState(() => agentClick());
  const timing = useRef<ReadTiming | undefined>(undefined);
  const recent = useResource(scope, () => {
    if (!painted && start !== undefined && !timing.current) timing.current = { start: performance.now() };
    return api.agent(id, place, false, painted ? undefined : timing.current);
  }, true, !history);
  const full = useResource(`${scope}:full`, () => api.agent(id, place, true), false, history);
  const page = full.data ? full : recent;
  const task = useResource(`task:${id}`, () => api.task(id), true, painted).data;
  const crew = task?.crew.flatMap((section) => section.agents.filter((row) => row.place));
  const row = crew?.find((row) => row.place?.execution === execution && row.place.agent === agent);
  const circles = row?.circles ? task?.circles : page.data?.circles;
  const ready = !!page.data;
  const hasContent = !!page.data?.thread.blocks.length;
  useLayoutEffect(() => {
    if (!ready || painted) return;
    const controls = performance.now();
    const cached = !timing.current?.headers;
    // The browser has had a paint opportunity between these two frames.
    let frame = requestAnimationFrame(() => {
      frame = requestAnimationFrame(() => {
        setPainted(true);
        if (start === undefined || !hasContent || !performance.measure) return;
        const name = 'honeypot.agent.paint';
        performance.clearMeasures(name);
        performance.measure(name, { start, detail: { cached, controls, read: cached ? null : timing.current } });
      });
    });
    return () => cancelAnimationFrame(frame);
  }, [ready, painted, hasContent, start]);
  const field = useRef<HTMLTextAreaElement>(null);
  const data = page.data && row ? { ...page.data, agent: row } : page.data;
  return (
    <Screen
      header={
        <>
          <Head tone={data?.agent.state === 'asks' ? 'yours' : data?.agent.state === 'working' ? 'going' : 'quiet'} back={{ label: t('agent.back'), to: href('tasks', id, 'agents') }} above={task?.title} title={data?.agent.name ?? ''}
            actions={data ? <AgentMenu task={id} place={place} page={data} /> : null}>
            {data ? <Doing page={data} answer={data.agent.state === 'asks' && task && asksYou(task) ? href('tasks', id) : null} /> : null}
          </Head>
          {data ? <Others task={id} crew={crew ?? data.crew} on={place} /> : null}
        </>
      }
      foot={
        data?.thread.can_write ? (
          <Composer
            scope={scope}
            label={t('write.agent', { name: data.agent.name })}
            images={data.thread.accepts_images}
            send={async (body) => {
              await sendAnswers(id, task?.questions ?? []);
              await api.agentMessage(id, place, body);
            }}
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
          <Thread thread={view.thread} scope={scope} task={id} here={place} write={() => field.current?.focus()}
            older={() => history ? full.reload() : setHistory(true)} olderFailed={!!full.error}>
            {full.error ? <p role="alert">{t('common.failed')}</p> : null}
            {circles ? (
              <Circles key={circles.alert} circles={circles} write={view.thread.can_write ? () => field.current?.focus() : null} />
            ) : null}
          </Thread>
        )}
      </Loaded>
    </Screen>
  );
}
