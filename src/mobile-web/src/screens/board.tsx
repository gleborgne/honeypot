// The Board: what changed since the last visit, what waits for the human, then the other tasks.

import { useEffect, useRef, useState, type ReactNode } from 'react';
import type { BoardView } from '../api/types/BoardView';
import type { FilterView } from '../api/types/FilterView';
import type { GroupKind } from '../api/types/GroupKind';
import type { ListFilter } from '../api/types/ListFilter';
import type { RequestCard } from '../api/types/RequestCard';
import type { RequestKind } from '../api/types/RequestKind';
import type { StoppedCard } from '../api/types/StoppedCard';
import { CloseAll } from './close-all';
import { Preview, PreviewButton, PreviewContext } from './preview';
import { ProjectBar, ProjectSheet } from './project-choice';
import { Pinned, Signals } from './signals';
import type { TaskRow } from '../api/types/TaskRow';
import { useWords } from '../i18n/strings';
import { boardLook, chooseLook } from '../state/board-look';
import { useKeptFocus } from '../state/kept-focus';
import { forgetPass, startPass, turnHref } from '../state/pass';
import { chooseProject, useBoard } from '../state/project';
import { href, requestHref } from '../state/router';
import { useStore } from '../state/store';
import { Empty, IconButton, IconLink } from '../ui/controls';
import { Fold } from '../ui/fold';
import { GroupTitle } from '../ui/glance';
import { Icon, type IconName } from '../ui/icons';
import { Line, Lines } from '../ui/lines';
import { Loaded, Screen, Title, useOnline } from '../ui/layout';
import { Nav } from './nav';
import { Markdown } from '../ui/markdown';
import { CompactList, FilterChips } from './board-list';
import { answersHere, QuickAnswers, SeeRequest, useShiftGuard, type Guard } from './quick-answer';
import { STOPPED_ICON, StoppedAnswer } from './stopped';
import { SeenSaid, Since, useAllSeen } from './since';
import { ToCheck } from './points-to-check';
import { ToTryEntry } from './to-try';
import { CardMenu } from './task-actions';
import { MoreButton, TaskCard, type Actions } from './task-card';
import { appear, reveal } from '../state/appear';

export const KIND_ICON: Record<RequestKind, IconName> = {
  permission: 'hand',
  question: 'message-circle',
  plan_review: 'file-text',
  review: 'eye',
  step_failure: 'triangle-alert',
};

function Digest({ title, text }: { title: string; text: string }) {
  const [open, setOpen] = useState(false);
  return (
    <section className={`digest${open ? ' open' : ''}`}>
      <button type="button" aria-expanded={open} onClick={() => setOpen(!open)}>
        <Icon name="clock" size={18} />
        <strong>{title}</strong>
        <Icon name="chevron-down" size={18} />
      </button>
      <Markdown text={text} />
    </section>
  );
}

/** What waits for the human: a task of theirs, or a request whose task is not on the Board. */
interface Mine {
  id: string;
  row: TaskRow | null;
  card: RequestCard | null;
  /** It asks nothing: it stopped. */
  stopped: StoppedCard | null;
}

/** What is waited for, and in which project: read before the title. */
function Kind({ card, stopped, project, pinned }: { card: RequestCard | null; stopped: StoppedCard | null; project: string | null; pinned: boolean }) {
  const { t } = useWords();
  const icon = card?.team ? 'users' : card ? KIND_ICON[card.kind] : stopped ? STOPPED_ICON[stopped.kind] : null;
  // What a team asks is none of the usual kinds: its sentence says it.
  const word = card ? (card.team ? null : t(`request.kind.${card.kind}`)) : stopped ? t(`stopped.${stopped.kind}`) : null;
  const text = [word, project].filter(Boolean).join(' · ');
  return text || pinned ? (
    <span className="gl-kind">
      {icon ? <Icon name={icon} size={14} /> : null}
      {text}
      {pinned ? <Pinned /> : null}
    </span>
  ) : null;
}

/** The first thing to answer. `skip` puts it after the others. */
function YourCard({ one: { row, card, stopped }, fresh, guard, skip, onActions }: {
  one: Mine;
  fresh: boolean;
  guard: Guard;
  skip: (() => void) | null;
  onActions: Actions;
}) {
  const { t } = useWords();
  const sentence = row?.sentence ?? card?.sentence ?? '';
  const title = row?.title ?? card?.task_title ?? '';
  const here = card !== null && answersHere(card);
  return (
    <article className="card gl-card hot">
      <a className="gl-enter" href={row ? href('tasks', row.id) : card ? requestHref(card) : '#/'}>
        <Kind card={card} stopped={stopped} project={row?.project ?? card?.project ?? null} pinned={row?.pinned === true} />
        <strong className="hot-title">{sentence || title}</strong>
        {row && <Signals row={row} />}
        <span className="hot-task">
          {[sentence ? title : null, row?.when ?? card?.since].filter(Boolean).join(' · ')}
          {row?.is_new ? <span className="gl-new">{t('board.is_new')}</span> : null}
        </span>
      </a>
      {/* Nobody allows a command they were not shown. */}
      {here && card.command && !sentence.includes(card.command) ? <code className="command">{card.command}</code> : null}
      {card?.held ? <span className="gl-small gl-mood-alert">{card.held}</span> : null}
      {here ? <QuickAnswers card={card} fresh={fresh} guard={guard} /> : null}
      {card && !here ? <SeeRequest card={card} tone="primary" /> : null}
      {!card && stopped ? <StoppedAnswer card={stopped} fresh={fresh} guard={guard} /> : null}
      {row || skip ? (
        <div className="hot-foot">
          {row && <PreviewButton row={row} />}
          <span className="gl-small">{row?.more}</span>
          {skip ? (
            <button type="button" className="gl-quiet" onClick={skip}>
              {t('board.skip')}
            </button>
          ) : null}
        </div>
      ) : null}
      {row ? (
        <span className="hot-menu">
          <MoreButton row={row} onActions={onActions} />
        </span>
      ) : null}
    </article>
  );
}

/** The next ones: a line each, answered where they open. */
function YourLine({ one: { row, card, stopped }, onActions }: { one: Mine; onActions: Actions }) {
  const { t } = useWords();
  const word = card && !card.team ? t(`request.kind.${card.kind}`) : stopped ? t(`stopped.${stopped.kind}`) : null;
  return (
    <Line
      to={row ? href('tasks', row.id) : card ? requestHref(card) : '#/'}
      tone="yours"
      name={row?.title ?? card?.task_title ?? ''}
      say={row?.sentence ?? card?.sentence ?? ''}
      when={row?.when ?? card?.since ?? ''}
      hidden={word}
      mark={row?.pinned ? <Pinned /> : null}
      detail={row && <Signals row={row} />}
      action={row && <MoreButton row={row} onActions={onActions} />}
    />
  );
}

/** Lines shown before the others are asked for. */
const NEXT = 3;

function Yours({ mine, fresh, guard, onActions }: { mine: Mine[]; fresh: boolean; guard: Guard; onActions: Actions }) {
  const { plural } = useWords();
  const [skipped, setSkipped] = useState<string[]>([]);
  const [all, setAll] = useState(false);
  // The latest one skipped comes last.
  const ordered = [...mine.filter((one) => !skipped.includes(one.id)), ...skipped.flatMap((id) => mine.filter((one) => one.id === id))];
  const [first, ...next] = ordered;
  if (!first) return null;
  // A line for one more takes no more room than the button that hides it.
  // Nor is a pinned task ever hidden.
  const shown = all || next.length <= NEXT + 1 ? next : next.filter((one, at) => at < NEXT || one.row?.pinned);
  const skip = () => {
    if (guard.open()) setSkipped([...skipped.filter((id) => id !== first.id), first.id]);
  };
  return (
    <>
      <YourCard key={first.id} one={first} fresh={fresh} guard={guard} skip={next.length > 0 ? skip : null} onActions={onActions} />
      {next.length > 0 ? (
        <Lines>
          {shown.map((one) => (
            <YourLine key={one.id} one={one} onActions={onActions} />
          ))}
          {shown.length < next.length ? (
            <li>
              <button type="button" className="line line-more" onClick={(event) => reveal(event.currentTarget.closest('ul'), () => setAll(true))}>
                {plural('board.more', next.length - shown.length)}
                <Icon name="chevron-down" size={18} />
              </button>
            </li>
          ) : null}
        </Lines>
      ) : null}
    </>
  );
}

function matching(search: string): (...texts: (string | null)[]) => boolean {
  const wanted = search.trim().toLocaleLowerCase();
  return (...texts) => wanted === '' || texts.some((text) => text?.toLocaleLowerCase().includes(wanted));
}

/** Shown open; the others are folds. */
const OPEN: GroupKind[] = ['pinned', 'watch', 'moving', 'finished'];

/** `since`: what changed since the last visit, after what waits for the human and what they pinned. */
function Content({ board, search, only, fresh, since, onActions }: {
  board: BoardView;
  search: string;
  only: ListFilter | null;
  fresh: boolean;
  since: ReactNode;
  onActions: Actions;
}) {
  const { t } = useWords();
  const online = useOnline();
  const match = matching(search);
  const ids = only && new Set(only.sections.flatMap((section) => section.tasks));
  const kept = (task: string) => ids === null || ids.has(task);
  const all = new Set(board.groups.flatMap((group) => group.rows.map((row) => row.id)));
  const groups = board.groups
    .map((group) => ({ ...group, rows: group.rows.filter((row) => kept(row.id) && match(row.title, row.project, row.sentence)) }))
    .filter((group) => group.rows.length > 0);
  const mine: Mine[] = [
    ...(groups.find((group) => group.kind === 'your_turn')?.rows ?? []).map((row) => ({
      id: row.request ?? row.id,
      row,
      card: board.requests.find((card) => card.id === row.request) ?? null,
      stopped: board.stopped.find((card) => card.task === row.id) ?? null,
    })),
    ...board.requests
      .filter((card) => !all.has(card.task) && kept(card.task) && match(card.task_title, card.project, card.sentence))
      .map((card) => ({ id: card.id, row: null, card, stopped: null })),
  ];
  // "Handle all" goes through everything: not offered while some of it is hidden.
  const narrowed = search.trim() !== '' || only !== null;
  const first = narrowed ? undefined : board.turns[0];
  // Tasks, like the title of the screen: one of them may ask several things.
  const tasks = new Set(mine.map((one) => one.row?.id ?? one.card?.task)).size;
  const guard = useShiftGuard(mine.map((one) => one.id));

  if (mine.length === 0 && groups.length === 0) {
    return narrowed ? (
      <Empty title={t('board.no_match')} />
    ) : (
      <>
        {since}
        <Empty title={t('board.empty_title')} text={t('board.empty_text')} />
      </>
    );
  }
  const others = groups.filter((group) => group.kind !== 'your_turn');
  const opened = (kind: GroupKind) =>
    others
      .filter((group) => group.kind === kind)
      .map((group) => (
        <section className="gl-list" key={group.kind}>
          <GroupTitle title={group.title} count={group.rows.length}>{narrowed ? null : <CloseAll group={group} />}</GroupTitle>
          <ul className="card lines">
            {group.rows.map((row) => (
              <TaskCard key={row.id} row={row} group={group.kind} onActions={onActions} />
            ))}
          </ul>
        </section>
      ));
  const folds = others.filter((group) => !OPEN.includes(group.kind));
  return (
    <>
      {mine.length > 0 ? (
        <section className="gl-list">
          <GroupTitle title={board.groups.find((group) => group.kind === 'your_turn')?.title ?? t('board.your_turn')} count={tasks}>
            {first && online ? (
              <a className="gl-all" href={turnHref(first, board)} onClick={() => startPass(board)}>
                {t('board.handle_all')} <Icon name="chevron-right" size={16} />
              </a>
            ) : null}
          </GroupTitle>
          <Yours mine={mine} fresh={fresh} guard={guard} onActions={onActions} />
        </section>
      ) : null}
      {opened('pinned')}
      {since}
      {opened('watch')}
      {opened('moving')}
      {board.digest && !narrowed ? <Digest title={board.digest.title} text={board.digest.text} /> : null}
      {opened('finished')}
      {folds.length > 0 ? (
        <div>
          {folds.map((group) => (
            <Fold key={group.kind} kind={group.kind} title={group.title} count={group.rows.length} open={narrowed}>
              <ul className="card lines">
                {group.rows.map((row) => (
                  <TaskCard key={row.id} row={row} group={group.kind} onActions={onActions} />
                ))}
              </ul>
            </Fold>
          ))}
        </div>
      ) : null}
    </>
  );
}

/** What the Board is reduced to, and the way back. */
function FilterBar({ title }: { title: string }) {
  const { t } = useWords();
  const heading = useRef<HTMLHeadingElement>(null);
  // The count that was tapped is gone: what it opened is read out, from its top.
  useEffect(() => {
    heading.current?.closest('[data-scroll]')?.scrollTo?.(0, 0);
    heading.current?.focus({ preventScroll: true });
  }, []);
  return (
    <div className="gl-filter">
      <h2 ref={heading} tabIndex={-1}>
        {title}
      </h2>
      <a className="btn btn-secondary" href="#/">
        <Icon name="x" size={16} />
        {t('board.show_all')}
      </a>
    </div>
  );
}

/** `only`: a count of "Since your last visit", or a chip of the list. */
export function Board({ only = null }: { only?: FilterView | null }) {
  // The points to review have a list of their own: they are judged one by one.
  return only === 'points_to_check' ? <ToCheck /> : <Tasks only={only} />;
}

function Tasks({ only }: { only: FilterView | null }) {
  const { t } = useWords();
  const online = useOnline();
  const board = useBoard();
  const data = board.data;
  const [search, setSearch] = useState<string | null>(null);
  // The task whose menu is open.
  const [acting, setActing] = useState<TaskRow | null>(null);
  // As the Board shows it now; once it is gone, as it was: there may be something left to say about it.
  const shown = data?.groups.flatMap((group) => group.rows).find((row) => row.id === acting?.id);
  const target = useRef<TaskRow | null>(null);
  if (shown || target.current?.id !== acting?.id) target.current = shown ?? acting;
  const [choosing, setChoosing] = useState(false);
  const [snapshot, setSnapshot] = useState<TaskRow | null>(null);
  // Deleted on the PC: the Board shows everything, and so says this phone.
  const gone = board.fresh && data?.project === null;
  useEffect(() => {
    if (gone) chooseProject(null);
  }, [gone]);
  // Kept while on screen: the count may be over meanwhile, its tasks are still there.
  const last = useRef<ListFilter | null>(null);
  const found = data?.filters.find((filter) => filter.filter === only) ?? null;
  if (found && found.count > 0) last.current = found;
  const line = only !== null && last.current?.filter === only ? last.current : null;
  const listed = useStore(boardLook) === 'list';
  const seen = useAllSeen();
  const news = (data?.since?.news.length ?? 0) > 0;
  const match = matching(search ?? '');
  useKeptFocus();
  // Back on the Board, the pass is over: the next one goes through everything again.
  useEffect(forgetPass, []);

  return (
    <Screen
      header={
        <>
          <header className={`home-head${listed ? ' li-head' : ''}`}>
            <Title>{(listed && found?.title) || (data?.title ?? 'HoneyPot')}</Title>
            <IconButton
              icon={listed ? 'layout-grid' : 'list'}
              label={t(listed ? 'list.as_cards' : 'list.as_list')}
              onClick={() => chooseLook(listed ? 'cards' : 'list')}
            />
            {listed && news && !seen.done ? (
              <IconButton icon="check-check" label={t('board.all_seen')} disabled={!online || seen.busy} onClick={seen.mark} />
            ) : null}
            {data && data.projects.length > 0 ? (
              <IconButton icon="funnel" label={t('project.filter')} aria-haspopup="dialog" onClick={() => setChoosing(true)} />
            ) : null}
            <IconButton
              icon={search === null ? 'search' : 'x'}
              label={t(search === null ? 'board.search' : 'board.close_search')}
              aria-expanded={search !== null}
              onClick={() => setSearch(search === null ? '' : null)}
            />
            <IconLink icon="settings" label={t('settings.title')} to="#/settings" />
          </header>
          {listed && data ? <FilterChips filters={data.filters} on={found} /> : null}
        </>
      }
      foot={<Nav on="tasks" waiting={{ tasks: (data?.turns.length ?? 0) > 0, projects: (data?.chats_waiting ?? 0) > 0 }} />}
    >
      {search === null ? null : (
        <input
          ref={appear}
          type="search"
          className="field"
          autoFocus
          aria-label={t('board.search')}
          placeholder={`${t('board.search')}…`}
          value={search}
          onChange={(event) => setSearch(event.target.value)}
        />
      )}
      {data?.project ? <ProjectBar name={data.project.name} /> : null}
      {data?.to_try && !only && search === null ? <ToTryEntry label={data.to_try} /> : null}
      <PreviewContext.Provider value={setSnapshot}>
        <Loaded resource={board}>
          {(view) => listed && found ? (
            <>
              <SeenSaid seen={seen} />
              <CompactList
                board={view}
                on={found}
                match={(row) => match(row.title, row.project, row.sentence)}
                searching={(search ?? '').trim() !== ''}
                fresh={board.fresh}
                onActions={setActing}
              />
            </>
          ) : (
            <>
              {only ? (
                <FilterBar key={only} title={line?.title ?? t('board.no_match')} />
              ) : null}
              {only && !line ? null : (
                <Content
                  board={view}
                  search={search ?? ''}
                  only={line}
                  fresh={board.fresh}
                  onActions={setActing}
                  since={!only && view.since && online && search === null ? <Since since={view.since} /> : null}
                />
              )}
            </>
          )}
        </Loaded>
      </PreviewContext.Provider>
      {snapshot && data && <Preview snapshot={snapshot} board={data} close={() => setSnapshot(null)} refresh={setSnapshot} />}
      {acting && target.current ? (
        // Another menu may be open by the time this one is over.
        <CardMenu key={acting.id} row={target.current} fresh={board.fresh} preview={() => setSnapshot(acting)} onClose={() => setActing((now) => (now === acting ? null : now))} />
      ) : null}
      {choosing && data ? <ProjectSheet board={data} onClose={() => setChoosing(false)} /> : null}
    </Screen>
  );
}
