// Under the last report: where the code stands now, and its two ways out, each behind a sheet that
// says what happens. The PC asks git: nothing here comes from the words of an agent.

import { useId, useState } from 'react';
import { api } from '../api/client';
import type { LeaveView } from '../api/types/LeaveView';
import type { LeaveWay } from '../api/types/LeaveWay';
import type { WorkLineView } from '../api/types/WorkLineView';
import { useWords } from '../i18n/strings';
import { GIT_APART_MS, useResource } from '../state/resource';
import { Button, Notice } from '../ui/controls';
import { Icon } from '../ui/icons';
import { Sheet } from '../ui/sheet';
import { useActing, type Acting } from './acting';

interface Asked {
  way: LeaveWay;
  ask: LeaveView;
  /** The code that was on the screen when the button was pressed. */
  seen: string;
}

function LeaveSheet({ asked, acting, send, onClose }: { asked: Asked; acting: Acting; send: (message: string | null) => void; onClose: () => void }) {
  const { t } = useWords();
  const id = useId();
  const { ask } = asked;
  const [message, setMessage] = useState(ask.message);
  return (
    <Sheet labelledBy={id} onClose={onClose}>
      <form
        className="stacked"
        onSubmit={(event) => {
          event.preventDefault();
          send(message?.trim() ?? null);
        }}
      >
        <h2 id={id} className="sheet-title">
          {ask.title}
        </h2>
        <p>{ask.why}</p>
        {message === null ? null : (
          <input type="text" className="field" aria-label={t('delivery.message')} value={message} onChange={(event) => setMessage(event.target.value)} />
        )}
        {acting.notice}
        <div className="sheet-buttons">
          <Button data-first onClick={onClose}>
            {t('common.cancel')}
          </Button>
          <button type="submit" className="btn btn-primary" disabled={acting.blocked || message?.trim() === ''}>
            {ask.button}
          </button>
        </div>
      </form>
    </Sheet>
  );
}

function WorkLine({ task, line, calls, fresh }: { task: string; line: WorkLineView; calls: boolean; fresh: boolean }) {
  const { t } = useWords();
  const acting = useActing(task, fresh);
  const [asked, setAsked] = useState<Asked | null>(null);
  const [conflict, setConflict] = useState<{ text: string; solve: string } | null>(null);
  // What was done; its own facts say the rest as soon as git is read again.
  const [told, setTold] = useState<string | null>(null);
  const { merge, propose } = line;

  const open = (way: LeaveWay, ask: LeaveView) => {
    acting.forget();
    setConflict(null);
    setTold(null);
    setAsked({ way, ask, seen: line.seen });
  };
  const send = async (message: string | null) => {
    if (!asked) return;
    const { way, ask, seen } = asked;
    const done = await acting.act({
      what: ['leave', line.place, way, message, seen],
      label: ask.button,
      send: async (key) => {
        const left = await api.leave(task, { key, place: line.place, way, message, seen });
        if (left.solve === null) setTold(left.text);
        else setConflict({ text: left.text, solve: left.solve });
      },
    });
    if (done) setAsked(null);
  };
  const solve = async () => {
    if (!conflict) return;
    const done = await acting.act({
      what: ['solve', conflict.solve],
      label: t('delivery.solve'),
      send: async (key) => {
        await api.taskMessage(task, { key, text: conflict.solve, images: [] });
        setTold(t('delivery.solving'));
      },
    });
    if (done) setConflict(null);
  };

  return (
    <div className="dl-line">
      {line.name ? <strong>{line.name}</strong> : null}
      <ul className="dl-facts">
        {line.facts.map((fact) => (
          <li key={fact.text} className={fact.settled ? 'dl-settled' : undefined}>
            <Icon name={fact.settled ? 'check' : 'clock'} size={16} />
            {fact.text}
          </li>
        ))}
      </ul>
      {conflict ? (
        <>
          <Notice tone="danger" icon="triangle-alert">
            {conflict.text}
          </Notice>
          <Button tone="primary" disabled={acting.blocked} onClick={() => void solve()}>
            {t('delivery.solve')}
          </Button>
        </>
      ) : null}
      {(merge && !conflict) || propose || line.pull_request ? (
        <div className="dl-ways">
          {merge && !conflict ? (
            <Button tone={calls ? 'primary' : 'secondary'} disabled={acting.blocked} onClick={() => open('merge', merge)}>
              {merge.button}
            </Button>
          ) : null}
          {propose ? (
            <Button disabled={acting.blocked} onClick={() => open('pull_request', propose)}>
              {propose.button}
            </Button>
          ) : null}
          {line.pull_request ? (
            <a className="btn btn-secondary" href={line.pull_request} target="_blank" rel="noopener noreferrer">
              {t('delivery.open')}
            </a>
          ) : null}
        </div>
      ) : null}
      {told ? (
        <Notice tone="ok" icon="check">
          {told}
        </Notice>
      ) : null}
      {asked ? <LeaveSheet asked={asked} acting={acting} send={(message) => void send(message)} onClose={() => setAsked(null)} /> : acting.notice}
    </div>
  );
}

/** `calls`: nothing else of the card does. */
export function Delivery({ task, calls, fresh }: { task: string; calls: boolean; fresh: boolean }) {
  // The same reading as the file of the task: git takes its time.
  const lines = useResource(`branches:${task}`, () => api.branches(task), true, true, GIT_APART_MS).data?.lines ?? [];
  if (lines.length === 0) return null;
  return (
    <div className="dl-list">
      {lines.map((line) => (
        <WorkLine key={line.place} task={task} line={line} calls={calls && lines.length === 1} fresh={fresh} />
      ))}
    </div>
  );
}
