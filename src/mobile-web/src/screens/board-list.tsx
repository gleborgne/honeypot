// The compact list: every task on a line, in the sections the PC made, under the chips that filter.

import { useLayoutEffect, useRef } from 'react';
import type { BoardView } from '../api/types/BoardView';
import type { GroupKind } from '../api/types/GroupKind';
import type { ListFilter } from '../api/types/ListFilter';
import type { ListSection } from '../api/types/ListSection';
import { CloseAll } from './close-all';
import { Pinned, Signals } from './signals';
import { MoreButton, type Actions } from './task-card';
import type { TaskRow } from '../api/types/TaskRow';
import { useWords } from '../i18n/strings';
import { go, href } from '../state/router';
import { Empty } from '../ui/controls';
import { Fold } from '../ui/fold';
import { GroupTitle, MarkSign, markOf, Sentence } from '../ui/glance';
import { Icon } from '../ui/icons';
import { answersHere, QuickAnswers, SeeRequest, useShiftGuard, type Guard } from './quick-answer';

/** The filters, in one row that slides sideways. Each one is an address, like the counts of the visit. */
export function FilterChips({ filters, on }: { filters: ListFilter[]; on: ListFilter | null }) {
  const { t } = useWords();
  const chosen = useRef<HTMLAnchorElement>(null);
  const before = useRef(on?.filter);
  useLayoutEffect(() => {
    chosen.current?.scrollIntoView?.({ inline: 'nearest', block: 'nearest' });
    if (before.current === on?.filter) return;
    before.current = on?.filter;
    // Another list: it is read from its top.
    chosen.current?.closest('.screen')?.querySelector('[data-scroll]')?.scrollTo?.(0, 0);
  }, [on?.filter]);
  return (
    <nav className="li-chips" aria-label={t('list.filters')}>
      {filters
        .filter((filter) => filter.chip)
        .map((filter) => {
          const to = filter.filter ? href('only', filter.filter) : '#/';
          const here = filter.filter === (on?.filter ?? null);
          return (
            <a
              key={filter.filter ?? 'all'}
              ref={here ? chosen : undefined}
              href={to}
              aria-current={here ? 'true' : undefined}
              className={filter.count === 0 ? 'li-zero' : undefined}
              onClick={(event) => {
                // "Back" leaves the list; it does not go through every chip that was tried.
                event.preventDefault();
                go(to, true);
              }}
            >
              {filter.label} <span>{filter.count}</span>
            </a>
          );
        })}
    </nav>
  );
}

function Line({ row, kind, board, fresh, guard, onActions }: {
  row: TaskRow;
  kind: GroupKind;
  board: BoardView;
  fresh: boolean;
  guard: Guard;
  onActions: Actions;
}) {
  const { t } = useWords();
  const asked = board.requests.find((card) => card.id === row.request && card.task === row.id);
  const card = kind === 'your_turn' && asked && answersHere(asked) ? asked : null;
  return (
    <li>
      <div className="peek-row">
        <a className="li-line" href={href('tasks', row.id)}>
          <span className="li-sign">
            {kind === 'waiting' && !row.circles ? (
              <span className="li-clock">
                <Icon name="clock" size={16} />
              </span>
            ) : (
              <MarkSign mark={markOf(row, kind)} />
            )}
          </span>
          <span className="li-title">
            <strong>{row.title}</strong>
            {row.pinned && kind !== 'pinned' ? <Pinned /> : null}
            {row.is_new ? (
              <span className="li-new">
                <span className="sr-only">{t('board.is_new')}</span>
              </span>
            ) : null}
          </span>
          <span className="gl-when">{row.when}</span>
          <Sentence text={row.sentence} mood={row.mood === 'alert' ? 'alert' : 'plain'} whole={card !== null} />
          <Signals row={row} />
        </a>
        <MoreButton row={row} onActions={onActions} />
      </div>
      {asked && !card && <SeeRequest card={asked} />}
      {card ? (
        <div className="li-answer">
          {/* Nobody allows a command they were not shown. */}
          {card.command && !row.sentence.includes(card.command) ? <code className="command">{card.command}</code> : null}
          {/* By request: what was said of the one before is not about the next one. */}
          <QuickAnswers key={card.id} card={card} fresh={fresh} guard={guard} />
          {row.more ? <span className="gl-small">{row.more}</span> : null}
        </div>
      ) : null}
    </li>
  );
}

/** Put away under their title: they answer no question by themselves. */
const FOLDED: GroupKind[] = ['later', 'snoozed', 'closed'];

export function CompactList({ board, on, match, searching, fresh, onActions }: {
  board: BoardView;
  on: ListFilter;
  /** Keeps what the words typed name. */
  match: (row: TaskRow) => boolean;
  searching: boolean;
  fresh: boolean;
  onActions: Actions;
}) {
  const { t } = useWords();
  const rows = new Map(board.groups.flatMap((group) => group.rows.map((row) => [row.id, row] as const)));
  const sections = on.sections
    .map((section) => ({ section, rows: section.tasks.flatMap((id) => rows.get(id) ?? []).filter(match) }))
    .filter((shown) => shown.rows.length > 0);
  const guard = useShiftGuard(sections.flatMap((shown) => shown.rows.map((row) => row.request ?? row.id)));

  if (sections.length === 0) {
    if (searching) return <Empty title={t('board.no_match')} />;
    return on.filter ? <Empty title={on.nothing ?? t('board.no_match')} /> : <Empty title={t('board.empty_title')} text={t('board.empty_text')} />;
  }
  const lines = (section: ListSection, shown: TaskRow[]) => (
    <ul className="card li-lines">
      {shown.map((row) => (
        <Line key={row.id} row={row} kind={section.kind} board={board} fresh={fresh} guard={guard} onActions={onActions} />
      ))}
    </ul>
  );
  const narrowed = on.filter !== null || searching;
  const count = (section: ListSection, shown: TaskRow[]) => (searching ? String(shown.length) : section.count);
  const closable = (section: ListSection) => {
    const group = narrowed ? undefined : board.groups.find((one) => one.kind === section.kind);
    return group ? <CloseAll group={group} /> : null;
  };
  const folds = sections.filter(({ section }) => FOLDED.includes(section.kind));
  return (
    <>
      {sections
        .filter(({ section }) => !FOLDED.includes(section.kind))
        .map(({ section, rows: shown }) => (
          <section className="li-section" key={section.kind}>
            <GroupTitle title={section.title} count={count(section, shown)}>{closable(section)}</GroupTitle>
            {lines(section, shown)}
          </section>
        ))}
      {folds.length > 0 ? (
        <div>
          {folds.map(({ section, rows: shown }) => (
            <Fold key={section.kind} kind={section.kind} title={section.title} count={count(section, shown)} open={narrowed}>
              {lines(section, shown)}
            </Fold>
          ))}
        </div>
      ) : null}
    </>
  );
}
