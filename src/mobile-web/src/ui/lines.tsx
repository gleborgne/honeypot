// A line that opens something: a coloured tile or a bar at the edge, a name, what it says, a chevron.

import type { ReactNode } from 'react';
import { Icon, type IconName } from './icons';

export type TileTone = 'run' | 'yours' | 'alert' | 'good' | 'muted';

export function Tile({ icon, tone, small = false }: { icon: IconName; tone: TileTone; small?: boolean }) {
  return (
    <span className={`tile tile-${tone}${small ? ' tile-small' : ''}`}>
      <Icon name={icon} size={small ? 16 : 20} />
    </span>
  );
}

export function Lines({ children }: { children: ReactNode }) {
  return <ul className="card lines">{children}</ul>;
}

/** `say` in red with `alert`. Without an `icon`, the tone is a bar at the left edge: the words get the width. */
export function Line({ to, icon, tone, name, say, when, alert = false, hidden, mark, detail, action }: {
  to: string;
  icon?: IconName;
  tone: TileTone;
  name: string;
  say?: string | null | undefined;
  when?: string | null;
  alert?: boolean;
  /** For screen readers: what the icon or the colour says. */
  hidden?: string | null;
  /** After the name. */
  mark?: ReactNode;
  detail?: ReactNode;
  action?: ReactNode;
}) {
  return (
    <li className={[action ? 'peek-row' : '', icon ? '' : `edge edge-${tone}`].filter(Boolean).join(' ') || undefined}>
      <a className="line" href={to}>
        {icon ? <Tile icon={icon} tone={tone} /> : null}
        <span className="line-words">
          <span className="line-name">{name}{mark ? <> {mark}</> : null}</span>
          {hidden ? <span className="sr-only">, {hidden}</span> : null}
          {say ? <span className={`line-say${alert ? ' gl-mood-alert' : ''}`}>{say}</span> : null}
          {detail}
        </span>
        {when ? <span className="gl-when">{when}</span> : null}
        <Icon name="chevron-right" size={18} />
      </a>
      {action}
    </li>
  );
}
