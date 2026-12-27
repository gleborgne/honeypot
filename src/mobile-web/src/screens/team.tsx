// The team of agents of a task: the offer, then who does what, and what it asks the human.

import { api } from '../api/client';
import type { AgentDownChoice } from '../api/types/AgentDownChoice';
import type { AgentDownView } from '../api/types/AgentDownView';
import type { SharedFileView } from '../api/types/SharedFileView';
import type { TeamAgentState } from '../api/types/TeamAgentState';
import type { TeamAgentView } from '../api/types/TeamAgentView';
import type { TeamDetailView } from '../api/types/TeamDetailView';
import type { TeamOfferView } from '../api/types/TeamOfferView';
import type { TeamPageView } from '../api/types/TeamPageView';
import type { VersionsCardView } from '../api/types/VersionsCardView';
import { useWords } from '../i18n/strings';
import { useKeptFocus } from '../state/kept-focus';
import { useResource } from '../state/resource';
import { href } from '../state/router';
import { Button, ButtonLink, Empty } from '../ui/controls';
import { GroupTitle } from '../ui/glance';
import { Icon, type IconName } from '../ui/icons';
import { Foot, Loaded, Screen } from '../ui/layout';
import { Away, useActing, type Acting } from './acting';
import { useSaid } from './points-parts';
import { useShiftGuard, type Guard } from './quick-answer';
import { Head } from './reading';
import { SkipTeam } from './turn';

const STATE: Record<TeamAgentState, { icon: IconName; tone: string }> = {
  works: { icon: 'loader-circle', tone: 'gl-run' },
  waits: { icon: 'clock', tone: 'gl-wait' },
  done: { icon: 'check', tone: 'gl-good' },
  failed: { icon: 'circle-x', tone: 'gl-alert' },
};

function Offer({ offer }: { offer: TeamOfferView }) {
  return (
    <>
      <p>{offer.lead}</p>
      <ul className="card tm-rows">
        {offer.parts.map((part) => (
          <li className="tm-row" key={part.name}>
            <Icon name="bot" />
            <h2 className="tm-name">{part.name}</h2>
            <span className="tm-meta">{part.model}</span>
            <div className="tm-second tm-meta">
              {part.work ? <p>{part.work}</p> : null}
              <p>{part.detail}</p>
            </div>
          </li>
        ))}
      </ul>
      {offer.fallback ? <p className="tm-meta">{offer.fallback}</p> : null}
      <p className="tm-meta">{offer.apart}</p>
      <p className="tm-meta">{offer.cost}</p>
    </>
  );
}

/** An agent stopped: nothing goes on for it without the human. */
function Down({ down, choose, acting }: { down: AgentDownView; choose: (choice: AgentDownChoice) => void; acting: Acting }) {
  return (
    <section className="card waiting gl-card">
      <div className="gl-head">
        <h2 className="gl-title">{down.title}</h2>
        <span className="gl-when">{down.at}</span>
      </div>
      <p>{down.text}</p>
      {down.choices.map((choice) => (
        <Button key={choice.choice} tone={choice.primary ? 'primary' : 'secondary'} disabled={acting.blocked} onClick={() => choose(choice)}>
          {choice.label}
        </Button>
      ))}
      <ul className="tm-does">
        {down.choices.map((choice) => (
          <li className="tm-meta" key={choice.choice}>
            {choice.does}
          </li>
        ))}
      </ul>
    </section>
  );
}

function ToCompare({ task, card }: { task: string; card: VersionsCardView }) {
  return (
    <section className="card waiting gl-card">
      <div className="gl-head">
        <h2 className="gl-title">{card.title}</h2>
        <span className="gl-when">{card.at}</span>
      </div>
      <p>{card.text}</p>
      <ButtonLink tone="primary" to={href('tasks', task, 'versions', card.which)}>
        {card.compare}
      </ButtonLink>
      <p className="tm-meta">{card.kept}</p>
      {card.more ? <p className="tm-meta">{card.more}</p> : null}
    </section>
  );
}

function Agent({ task, agent }: { task: string; agent: TeamAgentView }) {
  const { icon, tone } = STATE[agent.state];
  return (
    <li>
      <a className="tm-row" href={href('tasks', task, 'thread')} aria-label={`${agent.spoken} ${agent.open}`}>
        <span className={tone}>
          <Icon name={icon} />
        </span>
        <span className="tm-name">{agent.name}</span>
        <span className="tm-meta">{agent.time}</span>
        <span className="tm-second tm-meta">{agent.words}</span>
      </a>
    </li>
  );
}

function Shared({ task, file }: { task: string; file: SharedFileView }) {
  return (
    <li className="tm-row">
      <Icon name="files" />
      <span className="tm-whole">
        {file.path} {file.text}
      </span>
      <div className="tm-second">
        <p className="tm-meta">{file.detail}</p>
        {file.compare ? (
          <a className="tm-place" href={href('tasks', task, 'versions', file.compare.which)} aria-label={file.compare.spoken}>
            <span>{file.compare.label}</span>
          </a>
        ) : null}
      </div>
    </li>
  );
}

function Members({ task, team, acting, guard }: { task: string; team: TeamDetailView; acting: Acting; guard: Guard }) {
  const choose = (down: AgentDownView, choice: AgentDownChoice) => {
    // The card of another agent may have slid under the same finger.
    if (!guard.open()) return;
    const asked = { run: team.run, request: down.request, choice: choice.choice };
    void acting.act({
      what: [down.agent, asked],
      label: choice.label,
      confirm: choice.confirm,
      send: (key, confirmed) => api.chooseForAgent(task, down.agent, { key, confirmed, ...asked }),
    });
  };
  return (
    <>
      {team.down.map((down) => (
        <Down key={down.request} down={down} acting={acting} choose={(choice) => choose(down, choice)} />
      ))}
      {team.versions ? <ToCompare task={task} card={team.versions} /> : null}
      {team.groups.map((group, index) => (
        <section className="gl-list" key={group.title ?? index}>
          {group.title ? <GroupTitle title={group.title} count={group.agents.length} /> : null}
          <ul className="card tm-rows">
            {group.agents.map((agent) => (
              <Agent key={agent.id} task={task} agent={agent} />
            ))}
          </ul>
        </section>
      ))}
      {team.shared.length > 0 ? (
        <ul className="card tm-rows">
          {team.shared.map((file) => (
            <Shared key={file.path} task={task} file={file} />
          ))}
        </ul>
      ) : null}
    </>
  );
}

function Page({ view, of, fresh }: { view: TeamPageView; of: string | null; fresh: boolean }) {
  const { t } = useWords();
  const { task, offer, team, plan } = view;
  const acting = useActing(task, fresh);
  const said = useSaid(task);
  const guard = useShiftGuard(team?.down.map((down) => down.request) ?? []);
  const answer = (start: boolean) => {
    if (!offer) return;
    const asked = { document: offer.document, version: offer.version, seen: offer.seen, start };
    void acting.act({
      what: asked,
      label: start ? offer.start : offer.alone,
      confirm: offer.confirm,
      send: (key, confirmed) => api.answerTeam(task, { key, confirmed, ...asked }),
    });
  };
  const toPlan = plan ? <ButtonLink to={href('requests', plan)}>{view.open_plan}</ButtonLink> : null;
  return (
    <Screen
      className="team"
      header={
        <Head title={t(offer ? 'team.offer' : 'team.title')} home={href('tasks', task)}>
          <SkipTeam task={task} request={of} place={of === null ? 'offer' : 'team'} />
        </Head>
      }
      foot={
        offer || acting.notice || said ? (
          <Foot>
            {acting.notice}
            {said}
            {offer ? (
              <>
                <Button tone="primary" disabled={acting.blocked} onClick={() => answer(true)}>
                  {offer.start}
                </Button>
                <Button disabled={acting.blocked} onClick={() => answer(false)}>
                  {offer.alone}
                </Button>
              </>
            ) : null}
            <Away />
          </Foot>
        ) : null
      }
    >
      {offer ? <Offer offer={offer} /> : team ? <Members task={task} team={team} acting={acting} guard={guard} /> : <Empty title={t('team.none')} />}
      {toPlan}
      {acting.sheet}
    </Screen>
  );
}

export function Team({ id, of }: { id: string; of: string | null }) {
  const { t } = useWords();
  useKeptFocus();
  const team = useResource(`team:${id}/${of ?? ''}`, () => api.team(id, of));
  if (team.data) return <Page view={team.data} of={of} fresh={team.fresh} />;
  return (
    <Screen className="team" header={<Head title={t('team.title')} home={href('tasks', id)} />}>
      <Loaded resource={team}>{() => null}</Loaded>
    </Screen>
  );
}
