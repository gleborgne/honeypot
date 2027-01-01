// "Close all" on the finished tasks: they are named first, then closed one after the other.

import { useId, useRef, useState } from 'react';
import { api } from '../api/client';
import { ApiError } from '../api/http';
import type { BoardGroup } from '../api/types/BoardGroup';
import { useWords } from '../i18n/strings';
import { refresh } from '../state/resource';
import { tell } from '../state/told';
import { Button } from '../ui/controls';
import { Icon } from '../ui/icons';
import { useOnline } from '../ui/layout';
import { Sheet } from '../ui/sheet';
import { failure } from './failure';
import { appear } from '../state/appear';

interface One {
  id: string;
  title: string;
  project: string | null;
  /** `null`: not tried yet, or closed; else why it stays. */
  why: string | null;
  closed: boolean;
}

function CloseSheet({ all, onClose }: { all: One[]; onClose: () => void }) {
  const words = useWords();
  const { t, plural } = words;
  const online = useOnline();
  const id = useId();
  const [tasks, setTasks] = useState(all);
  const [state, setState] = useState<'asks' | 'closes' | 'over'>('asks');
  const stop = useRef(false);
  const done = tasks.filter((task) => task.closed).length;

  const run = async () => {
    setState('closes');
    let closed = 0;
    let failed = false;
    for (const task of all) {
      if (stop.current) break;
      let why: string | null = null;
      try {
        await api.close(task.id);
        closed += 1;
      } catch (error) {
        why = failure(words, error as Error);
        failed = true;
        // The PC is gone: the next ones would not go either.
        if (!(error instanceof ApiError)) stop.current = true;
      }
      setTasks((now) => now.map((one) => (one.id === task.id ? { ...one, why, closed: why === null } : one)));
    }
    refresh();
    if (closed > 0) tell({ text: plural('close_all.done', closed) });
    if (failed) setState('over');
    else onClose();
  };
  const leave = () => {
    if (state !== 'closes') return onClose();
    // The one under way ends first.
    stop.current = true;
  };

  return (
    <Sheet labelledBy={id} onClose={leave}>
      <h2 id={id} className="sheet-title">
        {plural('close_all.title', all.length)}
      </h2>
      <p className="strong">{t('close_all.text')}</p>
      <ul className="card names">
        {tasks.map((task) => (
          <li key={task.id}>
            <Icon name={task.closed ? 'check' : task.why ? 'triangle-alert' : 'archive'} size={18} />
            <span className="stack grow">
              <strong>{task.title}</strong>
              <span className={task.why ? 'alert' : 'gl-small'}>{task.why ?? task.project}</span>
            </span>
          </li>
        ))}
      </ul>
      {state === 'closes' ? <p ref={appear} role="status">{t('close_all.progress', { n: Math.min(done + 1, all.length), total: all.length })}</p> : null}
      <div className="sheet-buttons">
        {state === 'asks' ? (
          <Button tone="primary" disabled={!online} onClick={() => void run()}>
            {plural('close_all.yes', all.length)}
          </Button>
        ) : null}
        <Button data-first onClick={leave}>
          {t(state === 'asks' ? 'close_all.keep' : state === 'closes' ? 'close_all.stop' : 'common.close')}
        </Button>
      </div>
    </Sheet>
  );
}

/** Offered from two tasks on: a single one has its own menu. */
export function CloseAll({ group }: { group: BoardGroup }) {
  const { t } = useWords();
  const online = useOnline();
  // Those on screen when it was asked: one that ends afterwards is not touched.
  const [asked, setAsked] = useState<One[] | null>(null);
  const closes = group.rows.filter((row) => group.closes.includes(row.id));
  return (
    <>
      {closes.length > 1 ? (
        <button
          type="button"
          className="gl-all"
          disabled={!online}
          aria-haspopup="dialog"
          onClick={() => setAsked(closes.map(({ id, title, project }) => ({ id, title, project, why: null, closed: false })))}
        >
          {t('close_all.button')}
        </button>
      ) : null}
      {asked ? <CloseSheet all={asked} onClose={() => setAsked(null)} /> : null}
    </>
  );
}
