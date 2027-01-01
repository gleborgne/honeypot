// What an agent was asked and what it did, inside a thread.

import { useId, useState } from 'react';
import type { ThreadBlock } from '../api/types/ThreadBlock';
import type { ToolKind } from '../api/types/ToolKind';
import type { ToolView } from '../api/types/ToolView';
import { useWords } from '../i18n/strings';
import { agentHref } from '../state/router';
import { Icon, type IconName } from '../ui/icons';
import { Markdown } from '../ui/markdown';
import { reveal } from '../state/appear';

/** A longer order is folded: it is known by who gave it. */
const LONG = 280;

const TOOL: Record<ToolKind, IconName> = {
  read: 'file-text',
  search: 'search',
  write: 'file-pen',
  run: 'terminal',
  web: 'external-link',
  use: 'settings',
};

function Tool({ tool }: { tool: ToolView }) {
  const { t } = useWords();
  return (
    <li className={`tool tool-${tool.state} tool-${tool.kind}`}>
      <Icon name={tool.state === 'pending' ? 'loader-circle' : TOOL[tool.kind]} size={16} />
      <span className="tool-words">
        {tool.verb} <code>{tool.what}</code>
        {tool.state === 'failed' ? <span className="sr-only">, {t('step.failed')}</span> : null}
      </span>
      {tool.note ? <span className="gl-when">{tool.note}</span> : null}
    </li>
  );
}

/** `last`: what the agent does now, shown open. */
export function WorkBlock({ block, last }: { block: Extract<ThreadBlock, { type: 'work' }>; last: boolean }) {
  const { t } = useWords();
  const list = useId();
  const [chosen, setChosen] = useState<boolean | null>(null);
  const open = chosen ?? last;
  const working = block.lines.some((tool) => tool.state === 'pending');
  return (
    <div className={`work${block.failed ? ' work-failed' : ''}`}>
      <button type="button" aria-expanded={open} aria-controls={list} onClick={(event) => reveal(event.currentTarget.parentElement, () => setChosen(!open))}>
        <Icon name={working ? 'loader-circle' : 'terminal'} size={16} />
        <span className="grow">{block.title}</span>
        {block.failed ? <span className="work-bad">{block.failed}</span> : null}
        <Icon name={open ? 'chevron-down' : 'chevron-right'} size={18} />
      </button>
      <div id={list} hidden={!open}>
        {block.cut ? <p className="work-cut">{t('agent.older')}</p> : null}
        <ul>
          {block.lines.map((tool, index) => (
            <Tool key={index} tool={tool} />
          ))}
        </ul>
      </div>
    </div>
  );
}

export function OrderBlock({ block, task }: { block: Extract<ThreadBlock, { type: 'order' }>; task: string | null }) {
  const [open, setOpen] = useState(block.text.length <= LONG);
  const text = useId();
  return (
    <section className="card order">
      <button type="button" aria-expanded={open} aria-controls={text} onClick={(event) => reveal(event.currentTarget.parentElement, () => setOpen(!open))}>
        <Icon name="list-todo" size={16} />
        <strong className="grow">{block.title}</strong>
        <span className="gl-when">{block.stamp}</span>
        <Icon name={open ? 'chevron-down' : 'chevron-right'} size={18} />
      </button>
      <div id={text} hidden={!open}>
        <Markdown text={block.text} />
        {task && block.agent ? <OpenAgent to={agentHref(task, block.agent)} /> : null}
      </div>
    </section>
  );
}

function OpenAgent({ to }: { to: string }) {
  const { t } = useWords();
  return (
    <a className="gl-link lb-link" href={to}>
      {t('task.see_agent')}
    </a>
  );
}
