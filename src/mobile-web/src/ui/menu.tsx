// A menu: a sheet of lines, each with its icon. What cannot be taken back comes last, in red.

import { Fragment, useId, type ReactNode } from 'react';
import { useWords } from '../i18n/strings';
import { Icon, type IconName } from './icons';
import { Sheet } from './sheet';

export interface MenuLine {
  icon: IconName;
  label: string;
  /** What it does, when the label does not say it all. */
  hint?: string | null;
  /** At the end of the line. */
  side?: string | null;
  /** It leads to another choice. */
  more?: boolean;
  chosen?: boolean;
  danger?: boolean;
  disabled?: boolean;
  act: () => void;
}

function Line({ line }: { line: MenuLine }) {
  const id = useId();
  return (
    <button
      type="button"
      className={line.danger ? 'menu-danger' : undefined}
      // Read as a name, then what explains it.
      aria-labelledby={`${id}-name`}
      aria-describedby={line.hint || line.side ? `${id}-hint ${id}-side` : undefined}
      aria-current={line.chosen ? 'true' : undefined}
      disabled={line.disabled}
      onClick={line.act}
    >
      <Icon name={line.icon} size={22} />
      <span className="grow">
        <span id={`${id}-name`}>{line.label}</span>
        {line.hint ? <small id={`${id}-hint`}>{line.hint}</small> : null}
      </span>
      {line.side ? <small id={`${id}-side`}>{line.side}</small> : null}
      {line.chosen ? <Icon name="check" /> : line.more ? <Icon name="chevron-right" size={18} /> : null}
    </button>
  );
}

export function MenuLines({ groups }: { groups: (MenuLine | false | null)[][] }) {
  const shown = groups.map((group) => group.filter((line) => line !== false && line !== null)).filter((group) => group.length > 0);
  return (
    <div className="menu">
      {shown.map((group, index) => (
        <Fragment key={index}>
          {index > 0 ? <hr /> : null}
          {group.map((line, at) => (
            <Line key={at} line={line} />
          ))}
        </Fragment>
      ))}
    </div>
  );
}

export function MenuSheet({ title, detail, groups, note, close, children, onClose }: {
  title: string;
  /** Under the title. */
  detail?: string | null;
  groups: (MenuLine | false | null)[][];
  /** Under the lines. */
  note?: string;
  /** The way out; else "Cancel". */
  close?: string;
  /** Between the title and the lines. */
  children?: ReactNode;
  onClose: () => void;
}) {
  const { t } = useWords();
  const id = useId();
  return (
    <Sheet labelledBy={id} onClose={onClose}>
      <div className="stack">
        <h2 id={id} className="sheet-title">
          {title}
        </h2>
        {detail ? <p className="subtle menu-detail">{detail}</p> : null}
      </div>
      {children}
      <MenuLines groups={groups} />
      {note ? <p className="gl-small">{note}</p> : null}
      <button type="button" className="btn btn-secondary" data-first onClick={onClose}>
        {close ?? t('common.cancel')}
      </button>
    </Sheet>
  );
}
