// The card of a task that goes on without the human, or that is over. A tap on its words opens it.

import type { GroupKind } from '../api/types/GroupKind';
import { useShelf } from './shelf';
import { Signals } from './signals';
import type { TaskRow } from '../api/types/TaskRow';
import { useWords } from '../i18n/strings';
import { openCards, toggleCard } from '../state/open-cards';
import { href } from '../state/router';
import { useStore } from '../state/store';
import { IconButton } from '../ui/controls';
import { Bar, Chips, MarkSign, markOf, Sentence } from '../ui/glance';
import { useOnline } from '../ui/layout';
import { reveal } from '../state/appear';

/** Nothing is left to follow there: these cards start small. */
const SMALL: GroupKind[] = ['finished', 'closed'];

/** Opens the menu of a task. */
export type Actions = (row: TaskRow) => void;

export function MoreButton({ row, onActions }: { row: TaskRow; onActions: Actions }) {
  const { t } = useWords();
  const online = useOnline();
  return (
    <IconButton
      icon="ellipsis-vertical"
      label={t('board.card_actions', { title: row.title })}
      aria-haspopup="dialog"
      disabled={!online}
      onClick={() => onActions(row)}
    />
  );
}

/** `onActions` opens the menu of the task; the Board holds it, since the card may leave the list meanwhile. */
export function TaskCard({ row, group, onActions }: { row: TaskRow; group: GroupKind; onActions: Actions }) {
  const { t } = useWords();
  const online = useOnline();
  const shelf = useShelf();
  const opened = useStore(openCards).has(row.id);
  const { measure } = row;
  const mark = markOf(row, group);
  const folds = SMALL.includes(group);
  const small = folds && !opened;
  return (
    <li className={`row-item${small ? ' row-small' : ''}${mark === 'moving' ? ' edge edge-run' : ''}`}>
      <a className="row-task" href={href('tasks', row.id)}>
        <span className="gl-head">
          {mark === 'moving' ? null : <MarkSign mark={mark} />}
          <strong className="row-title">{row.title}</strong>
          {/* A dot on a small card: the title needs the width. */}
          {row.is_new ? <span className={small ? 'li-new' : 'gl-new'}>{small ? <span className="sr-only">{t('board.is_new')}</span> : t('board.is_new')}</span> : null}
          {measure?.count && !small ? <span className={`row-count row-count-${measure.mood}`} aria-hidden="true">{measure.count}</span> : null}
        </span>
        {/* An alert is never folded away. */}
        <Signals row={row} />
        {small && !row.sources?.length && row.mood !== 'alert' ? null : <Sentence text={row.sentence} mood={row.mood} />}
        {measure && !small ? measure.count ? <><span className="sr-only">{measure.words}</span><Bar measure={measure} /></> : <span className="gl-small">{measure.words}</span> : null}
        <span className="row-foot">
          <span className="gl-small">{[row.project, row.when].filter(Boolean).join(' · ')}</span>
          {small ? null : <Chips chips={row.chips.filter((chip) => chip.text !== row.warning)} />}
        </span>
      </a>
      <span className="row-tools">
        {row.pinned ? (
          <IconButton icon="pin" label={t('shelf.unpin_task', { title: row.title })} disabled={!online} onClick={() => shelf.pin(row.id, false)} />
        ) : null}
        {group === 'snoozed' ? (
          <IconButton icon="archive-restore" label={t('shelf.wake_task', { title: row.title })} disabled={!online} onClick={() => shelf.wake(row.id)} />
        ) : null}
        {folds ? (
          <IconButton
            icon={opened ? 'chevron-down' : 'chevron-right'}
            label={t('board.card_details', { title: row.title })}
            aria-expanded={opened}
            onClick={(event) => reveal(event.currentTarget.closest('li')?.querySelector('.row-task'), () => toggleCard(row.id))}
          />
        ) : null}
        <MoreButton row={row} onActions={onActions} />
      </span>
    </li>
  );
}
