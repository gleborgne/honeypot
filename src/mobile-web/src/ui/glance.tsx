// What says where a task stands: its mark, its measure, its chips. The words come from the PC.

import type { ReactNode } from 'react';
import type { ChipKindView } from '../api/types/ChipKindView';
import type { ChipView } from '../api/types/ChipView';
import type { GroupKind } from '../api/types/GroupKind';
import type { MeasureView } from '../api/types/MeasureView';
import type { MoodView } from '../api/types/MoodView';
import type { TaskRow } from '../api/types/TaskRow';
import { Icon, type IconName } from './icons';

const CHIP: Record<ChipKindView, IconName> = {
  to_decide: 'circle-question-mark',
  points: 'list-checks',
  action: 'terminal',
  files: 'file-pen',
  at_work: 'bot',
  plan: 'list-todo',
  tests: 'circle-check',
  document: 'file-text',
};

export type Mark = 'yours' | 'circles' | 'moving' | 'done' | 'still';

export function markOf(row: TaskRow, group: GroupKind): Mark {
  if (group === 'your_turn') return 'yours';
  if (row.circles) return 'circles';
  if (group.startsWith('done')) return 'done';
  // The group of the pinned tasks mixes those at work with the others.
  return group === 'moving' || (group === 'pinned' && row.menu.can_pause) ? 'moving' : 'still';
}

export function MarkSign({ mark }: { mark: Mark }) {
  if (mark === 'circles') return <span className="gl-alert"><Icon name="refresh-cw-off" size={16} /></span>;
  if (mark === 'done') return <span className="gl-good"><Icon name="circle-check" size={16} /></span>;
  return <span className={`gl-dot gl-dot-${mark}`} />;
}

export function Bar({ measure }: { measure: MeasureView }) {
  return (
    <span className={`gl-bar gl-bar-${measure.mood}${measure.segments.length > 20 ? ' gl-bar-many' : ''}`} aria-hidden="true">
      {measure.segments.map((segment, index) => (
        <i key={index} className={`gl-${segment}`} />
      ))}
    </span>
  );
}

export function Measure({ measure }: { measure: MeasureView }) {
  return (
    <>
      <span className="gl-measure">
        {/* The words beside it say the same to a screen reader. */}
        {measure.segments.length > 0 ? <Bar measure={measure} /> : null}
        <span className="gl-num">{measure.words}</span>
      </span>
      {measure.others.map((words) => (
        <span className="gl-small" key={words}>
          {words}
        </span>
      ))}
    </>
  );
}

export function Chips({ chips }: { chips: ChipView[] }) {
  if (chips.length === 0) return null;
  return (
    <span className="gl-chips">
      {chips.map((chip, index) => (
        <span key={index} className={`gl-mood-${chip.mood}`}>
          <Icon name={CHIP[chip.kind]} size={14} />
          {chip.text}
        </span>
      ))}
    </span>
  );
}

export function Sentence({ text, mood, whole = false }: { text: string; mood: MoodView; whole?: boolean }) {
  return text ? <span className={`gl-say gl-mood-${mood}${whole ? '' : ' gl-two'}`}>{text}</span> : null;
}

export function GroupTitle({ title, count, children }: { title: string; count?: number | string; children?: ReactNode }) {
  return (
    <div className="gl-group">
      <h2>
        {title}
        {count === undefined ? null : <span> {count}</span>}
      </h2>
      {children}
    </div>
  );
}
