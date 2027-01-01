// A group folded under its title and its count.

import { useState, type ReactNode } from 'react';
import type { GroupKind } from '../api/types/GroupKind';
import { Icon, type IconName } from './icons';
import { appear } from '../state/appear';

const FOLD_ICON: Partial<Record<GroupKind, IconName>> = { waiting: 'clock', snoozed: 'clock' };

/** `open`: it cannot stay folded, what is looked for may be in it. */
export function Fold({ kind, title, count, open, children }: { kind: GroupKind; title: string; count: number | string; open: boolean; children: ReactNode }) {
  const [shown, setShown] = useState(false);
  const expanded = shown || open;
  return (
    <section>
      <h2 className="fold-head">
        <button type="button" className={`fold fold-${kind}`} aria-expanded={expanded} onClick={() => setShown(!expanded)}>
          <Icon name={FOLD_ICON[kind] ?? 'folder'} size={18} />
          <span className="grow">{title}</span>
          <span>{count}</span>
          <Icon name={expanded ? 'chevron-down' : 'chevron-right'} size={18} />
        </button>
      </h2>
      {expanded ? <div ref={appear} className="list">{children}</div> : null}
    </section>
  );
}
