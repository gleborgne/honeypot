// The agents of a task: who works, who waits, who is over. Each one opens.

import type { AgentLine } from '../api/types/AgentLine';
import type { CrewRow } from '../api/types/CrewRow';
import type { CrewState } from '../api/types/CrewState';
import type { TaskView } from '../api/types/TaskView';
import { useWords } from '../i18n/strings';
import { agentHref, href } from '../state/router';
import { ButtonLink, Empty } from '../ui/controls';
import { GroupTitle } from '../ui/glance';
import type { IconName } from '../ui/icons';
import { Line, Lines, type TileTone } from '../ui/lines';

const STATE: Record<CrewState, { icon: IconName; tone: TileTone }> = {
  asks: { icon: 'hand', tone: 'yours' },
  working: { icon: 'bot', tone: 'run' },
  asleep: { icon: 'clock', tone: 'muted' },
  queued: { icon: 'clock', tone: 'muted' },
  done: { icon: 'check', tone: 'good' },
  failed: { icon: 'triangle-alert', tone: 'alert' },
  cut: { icon: 'square', tone: 'muted' },
};

const CIRCLES = { icon: 'refresh-cw-off', tone: 'alert' } as const;

function CrewLine({ task, agent }: { task: string; agent: CrewRow }) {
  const { t } = useWords();
  const look = agent.circles ? CIRCLES : STATE[agent.state];
  return (
    <Line
      to={agentHref(task, agent.place)}
      {...look}
      name={agent.name}
      hidden={t(`agent.state.${agent.state}`)}
      say={agent.line}
      when={agent.when}
      alert={agent.circles || agent.state === 'failed'}
    />
  );
}

export function Crew({ task }: { task: TaskView }) {
  const { t } = useWords();
  const { team, crew } = task;
  const none = crew.length === 0 && !team;
  return (
    <div className="gl-list">
      {task.can_add_agent ? <ButtonLink to={href('tasks', task.id, 'agents', 'new')}>{t('new_agent.add')}</ButtonLink> : null}
      {none ? <Empty title={t('task.no_crew')} /> : null}
      {team ? (
        <Lines>
          <Line to={href('tasks', task.id, 'team')} icon="users" tone="run" name={team.title} say={team.detail} />
        </Lines>
      ) : null}
      {crew.map((section) => (
        <section className="gl-list" key={section.kind}>
          <GroupTitle title={section.title} count={section.agents.length} />
          <Lines>
            {section.agents.map((agent) => (
              <CrewLine key={agentHref(task.id, agent.place)} task={task.id} agent={agent} />
            ))}
          </Lines>
        </section>
      ))}
    </div>
  );
}

/** Those at work, on the summary. Those that wait for another one are listed, not counted. */
export function AtWork({ task, agents }: { task: string; agents: AgentLine[] }) {
  const { t } = useWords();
  if (agents.length === 0) return null;
  return (
    <section className="gl-list">
      <GroupTitle title={t('task.at_work')} count={agents.filter((agent) => agent.working).length} />
      <Lines>
        {agents.map((agent) => (
          <Line
            key={agentHref(task, agent.place)}
            to={agentHref(task, agent.place)}
            {...(agent.circles ? CIRCLES : STATE[agent.working ? 'working' : 'asleep'])}
            name={agent.name}
            say={agent.does}
            alert={agent.circles}
          />
        ))}
      </Lines>
    </section>
  );
}
