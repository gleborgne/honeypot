// The card of a task that goes on without the human, or that is over. A tap on its words opens it.

import type { GroupKind } from '../api/types/GroupKind';
import { PreviewButton } from './preview';
import { Signals } from './signals';
import type { TaskRow } from '../api/types/TaskRow';
import { useWords } from '../i18n/strings';
import { openCards, toggleCard } from '../state/open-cards';
import { href } from '../state/router';
import { useStore } from '../state/store';
import { IconButton } from '../ui/controls';
import { Bar, Chips, MarkSign, markOf, Sentence } from '../ui/glance';
import { useOnline } from '../ui/layout';

/** Nothing is left to follow there: these cards start small. */
const SMALL: GroupKind[] = ['finished', 'closed'];

/** `onActions` opens the menu of the task; the Board holds it, since the card may leave the list meanwhile. */
export function TaskCard({ row, group, onActions }: { row: TaskRow; group: GroupKind; onActions: (task: string) => void }) {
  const { t } = useWords();
  const online = useOnline();
  const opened = useStore(openCards).has(row.id);
  const { measure } = row;
  const mark = markOf(row, group);
  const folds = SMALL.includes(group);
  const small = folds && !opened;
  return (
    <li className={`row-item${small ? ' row-small' : ''}`}>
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
        <PreviewButton row={row} compact />
        {folds ? (
          <IconButton
            icon={opened ? 'chevron-down' : 'chevron-right'}
            label={t('board.card_details', { title: row.title })}
            aria-expanded={opened}
            onClick={() => toggleCard(row.id)}
          />
        ) : null}
        <IconButton
          icon="ellipsis-vertical"
          label={t('board.card_actions', { title: row.title })}
          aria-haspopup="dialog"
          disabled={!online}
          onClick={() => onActions(row.id)}
        />
      </span>
    </li>
  );
}
