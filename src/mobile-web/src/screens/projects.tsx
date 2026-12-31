// The projects, and the sheet of one: what waits there, its chats, what it remembers, its pull
// requests and what is planned.

import { useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { api } from '../api/client';
import type { ChatRow } from '../api/types/ChatRow';
import type { ProjectPage } from '../api/types/ProjectPage';
import type { ProjectWait } from '../api/types/ProjectWait';
import { useWords } from '../i18n/strings';
import { aim, draft } from '../state/draft';
import { rememberProject } from '../state/last-choice';
import { chooseProject } from '../state/project';
import { useResource } from '../state/resource';
import { go, href, type ProjectTab } from '../state/router';
import { Button, ButtonLink, Empty, IconLink } from '../ui/controls';
import { GroupTitle } from '../ui/glance';
import { Icon } from '../ui/icons';
import { Loaded, Screen, Title } from '../ui/layout';
import { Line, Lines } from '../ui/lines';
import { ChatMenu } from './chat-menu';
import { ChatLine } from './chats';
import { Nav } from './nav';
import { Memory } from './project-memory';
import { Planned } from './project-planned';
import { Pulls } from './project-pulls';

export function Projects() {
  const { t } = useWords();
  const projects = useResource('projects', api.projects);
  const board = useResource('board', api.board);
  return (
    <Screen
      header={
        <header className="home-head">
          <Title>{t('projects.title')}</Title>
        </header>
      }
      foot={
        <Nav
          on="projects"
          waiting={{ tasks: (board.data?.turns.length ?? 0) > 0, projects: projects.data?.some((project) => project.chat_waits) ?? false }}
        />
      }
    >
      <Loaded resource={projects}>
        {(rows) =>
          rows.length === 0 ? (
            <Empty title={t('projects.empty_title')} text={t('projects.empty_text')} />
          ) : (
            <Lines>
              {rows.map((project) => (
                <Line
                  key={project.id}
                  to={href('projects', project.id)}
                  icon="folder"
                  tone={project.waits || project.chat_waits ? 'yours' : 'muted'}
                  name={project.name}
                  say={project.waits ?? project.detail}
                  detail={
                    project.chat_waits ? (
                      <span className="line-say alert">{t('projects.chat_waits')}</span>
                    ) : project.place ? (
                      <span className="line-say">{project.place}</span>
                    ) : null
                  }
                />
              ))}
            </Lines>
          )
        }
      </Loaded>
    </Screen>
  );
}

function Tabs({ id, on, page }: { id: string; on: ProjectTab; page: ProjectPage | undefined }) {
  const { t } = useWords();
  const tabs = [
    { tab: 'overview', to: href('projects', id), waits: 0 },
    { tab: 'chats', to: href('projects', id, 'chats'), waits: 0 },
    { tab: 'memory', to: href('projects', id, 'memory'), waits: page?.facts ?? 0 },
    { tab: 'pulls', to: href('projects', id, 'pulls'), waits: page?.pulls ?? 0 },
    { tab: 'planned', to: href('projects', id, 'planned'), waits: 0 },
  ] as const satisfies readonly { tab: ProjectTab; to: string; waits: number }[];
  // On a narrow phone the tabs slide: the one that is open is in sight.
  const row = useRef<HTMLElement>(null);
  const counts = `${page?.facts}:${page?.pulls}:${page?.chat_waits}`;
  useLayoutEffect(() => {
    const open = row.current?.querySelector<HTMLElement>('[aria-current]');
    if (row.current && open) row.current.scrollLeft = open.offsetLeft - (row.current.clientWidth - open.offsetWidth) / 2;
  }, [on, counts]);
  return (
    <nav ref={row} className="tabs pj-tabs" aria-label={t('projects.views')}>
      {tabs.map(({ tab, to, waits }) => (
        <a key={tab} href={to} aria-current={tab === on ? 'page' : undefined}>
          {t(`projects.tab.${tab}`)}
          {waits > 0 ? (
            <>
              <span className="tab-count tab-yours" aria-hidden="true">
                {waits}
              </span>
              <span className="sr-only">, {t('projects.to_see', { count: waits })}</span>
            </>
          ) : null}
          {tab === 'chats' && on !== 'chats' && page?.chat_waits ? (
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

export function Project({ id, tab }: { id: string; tab: ProjectTab }) {
  const { t } = useWords();
  const page = useResource(`project:${id}`, () => api.project(id));
  return (
    <Screen
      header={
        <>
          <header className="task-head">
            <div className="task-head-row">
              <IconLink icon="chevron-left" label={t('projects.back')} to="#/projects" />
              <div className="grow">
                <Title>{page.data?.name ?? ''}</Title>
                {page.data?.place ? <span className="meta">{page.data.place}</span> : null}
              </div>
            </div>
          </header>
          <Tabs id={id} on={tab} page={page.data} />
        </>
      }
    >
      {tab === 'overview' ? <Loaded resource={page}>{(data) => <Overview page={data} />}</Loaded> : null}
      {tab === 'chats' ? <ProjectChats id={id} /> : null}
      {tab === 'memory' ? <Memory id={id} /> : null}
      {tab === 'pulls' ? <Pulls id={id} /> : null}
      {tab === 'planned' ? <Planned id={id} /> : null}
    </Screen>
  );
}

const ICON = { task: 'hand', pull: 'git-branch', facts: 'lightbulb' } as const;

function waitHref(project: string, wait: ProjectWait): string {
  if (wait.kind === 'task' && wait.task) return href('tasks', wait.task);
  return href('projects', project, wait.kind === 'pull' ? 'pulls' : 'memory');
}

function Overview({ page }: { page: ProjectPage }) {
  const { t } = useWords();
  const { id } = page;
  return (
    <div className="gl-list">
      {page.description ? <p>{page.description}</p> : null}
      <div className="buttons">
        <Button
          onClick={() => {
            rememberProject(id);
            aim(draft('new-task'), { project: id, runner: null });
            go('#/new');
          }}
        >
          {t('projects.new_task')}
        </Button>
        <Button
          onClick={() => {
            chooseProject(id);
            go('#/');
          }}
        >
          {t('projects.board')}
        </Button>
      </div>
      <GroupTitle title={page.waits_title} />
      {page.waits.length > 0 ? (
        <Lines>
          {page.waits.map((wait, index) => (
            <Line key={index} to={waitHref(id, wait)} icon={ICON[wait.kind]} tone="yours" name={wait.title} say={wait.text} />
          ))}
        </Lines>
      ) : null}
      {page.more_waits ? <p className="gl-small">{page.more_waits}</p> : null}
      <GroupTitle title={page.moves_title} />
      {page.moves.length > 0 ? (
        <Lines>
          {page.moves.map((move) => (
            <Line key={move.task} to={href('tasks', move.task)} icon="bot" tone="run" name={move.title} say={move.text} />
          ))}
        </Lines>
      ) : null}
      {page.others ? <p className="gl-small">{page.others}</p> : null}
      <dl className="card gl-card pj-facts">
        {page.repos.length > 0 ? (
          <Fact name={t('projects.repos')}>
            {page.repos.map((repo) => (
              <span key={repo.name}>
                {repo.name} <span className="subtle">{repo.text}</span>
              </span>
            ))}
          </Fact>
        ) : null}
        <Fact name={t('projects.week')}>{page.week}</Fact>
        <Fact name={t('projects.next')}>
          {page.next ? (
            <span>
              {page.next.title} <span className="subtle">{page.next.when}</span>
            </span>
          ) : (
            t('projects.next_none')
          )}
        </Fact>
      </dl>
    </div>
  );
}

function Fact({ name, children }: { name: string; children: ReactNode }) {
  return (
    <div>
      <dt>{name}</dt>
      <dd>{children}</dd>
    </div>
  );
}

function ProjectChats({ id }: { id: string }) {
  const { t } = useWords();
  const chats = useResource(`chats:${id}`, () => api.projectChats(id));
  const [menu, setMenu] = useState<ChatRow | null>(null);
  return (
    <div className="gl-list">
      <ButtonLink to={href('chats', 'new', id)}>
        <Icon name="plus" size={18} />
        {t('chats.new')}
      </ButtonLink>
      <Loaded resource={chats}>
        {(rows) =>
          rows.length === 0 ? (
            <Empty title={t('chats.empty_title')} text={t('chats.empty_text')} />
          ) : (
            <ul className="card chat-list">
              {rows.map((chat) => (
                <ChatLine key={chat.id} chat={chat} onMenu={() => setMenu(chat)} />
              ))}
            </ul>
          )
        }
      </Loaded>
      {menu ? <ChatMenu key={menu.id} chat={menu} gone={() => undefined} onClose={() => setMenu(null)} /> : null}
    </div>
  );
}
