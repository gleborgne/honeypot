// The facts under a text: files, tests, documents. Some open what they are about.

import type { FactKind } from '../api/types/FactKind';
import type { FactView } from '../api/types/FactView';
import { documentHref } from '../state/router';
import { Icon, type IconName } from './icons';

const MARK: Record<FactKind, IconName | null> = {
  files: 'file-pen',
  tests_passed: 'circle-check',
  tests_failed: 'circle-x',
  document: 'file-text',
  points: 'list-checks',
  plain: null,
};

/** `changes`: where the changes they speak of are read. */
export function Facts({ facts, task, changes }: { facts: FactView[]; task: string; changes: string }) {
  if (facts.length === 0) return null;
  return (
    <ul className="gl-chips lb-facts">
      {facts.map((fact, index) => {
        const mark = MARK[fact.kind];
        const to = fact.document ? documentHref(task, fact.document.name, fact.document.version) : fact.changes ? changes : null;
        const inside = (
          <>
            {mark ? <Icon name={mark} size={14} /> : null}
            <span>{fact.text}</span>
          </>
        );
        return (
          <li key={index} className={fact.kind === 'tests_failed' ? 'gl-mood-alert' : undefined}>
            {to ? <a href={to}>{inside}</a> : <span>{inside}</span>}
          </li>
        );
      })}
    </ul>
  );
}
