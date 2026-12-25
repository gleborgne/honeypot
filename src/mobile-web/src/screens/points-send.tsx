// The band under the list: which points leave, to whom and when.

import { useId, useRef, useState } from 'react';
import { confirmedStart, Cancelled } from '../api/answer';
import { api } from '../api/client';
import { newKey } from '../api/key';
import type { PointBandView } from '../api/types/PointBandView';
import type { PointDoneView } from '../api/types/PointDoneView';
import type { PointToTaskView } from '../api/types/PointToTaskView';
import type { PointWayView } from '../api/types/PointWayView';
import type { RunnerChoice } from '../api/types/RunnerChoice';
import { useWords } from '../i18n/strings';
import { useResource } from '../state/resource';
import { go, href } from '../state/router';
import { startSpec } from '../ui/confirm-answer';
import { Button, IconButton, Notice } from '../ui/controls';
import { Icon } from '../ui/icons';
import { useOnline } from '../ui/layout';
import { Sheet, useConfirm } from '../ui/sheet';
import { useSend } from './points-parts';
import { Runners } from './task-actions';

/** A new task with the points: its name, or the one the PC proposes. */
function ToTask({ form, busy, problem, create, onClose }: {
  form: PointToTaskView;
  busy: boolean;
  problem: string | null;
  create: (title: string) => void;
  onClose: () => void;
}) {
  const id = useId();
  const online = useOnline();
  const [title, setTitle] = useState('');
  return (
    <Sheet labelledBy={id} onClose={onClose}>
      <form
        className="writing"
        onSubmit={(event) => {
          event.preventDefault();
          if (online && !busy) create(title);
        }}
      >
        <h2 id={id} className="sheet-title">
          {form.title}
        </h2>
        <label className="labelled">
          {form.name}
          <input className="field" data-first placeholder={form.placeholder} value={title} onChange={(event) => setTitle(event.target.value)} />
        </label>
        <p className="meta">{form.detail}</p>
        {problem ? (
          <Notice tone="danger" icon="triangle-alert">
            {problem}
          </Notice>
        ) : null}
        <div className="sheet-buttons">
          <Button onClick={onClose}>{form.cancel}</Button>
          <Button tone="primary" type="submit" disabled={!online || busy}>
            {form.create}
          </Button>
        </div>
      </form>
    </Sheet>
  );
}

export function SendBand({ task, band, stale, sent }: {
  task: string;
  band: PointBandView;
  /** The words on screen are not about the ticked points yet. */
  stale: boolean;
  sent: (done: PointDoneView) => void;
}) {
  const words = useWords();
  const { t } = words;
  const online = useOnline();
  const title = useId();
  const [open, setOpen] = useState<'ways' | 'runners' | 'task' | null>(null);
  const { busy, problem, send, forget } = useSend();
  const { sheet, ask } = useConfirm(!online);
  // A confirmed start is another one than the first try: it has its own key, kept for a retry.
  const confirmedKeys = useRef(new Map<string, string>());
  // Read for the start: which project the task runs in.
  const read = useResource(`task:${task}`, () => api.task(task));

  // The band offers no start for a run that is stopped half-way; this is the task without a project.
  const startable = read.data?.can_start !== false;

  const close = () => {
    setOpen(null);
    forget();
  };
  const take = (way: PointWayView) => {
    forget();
    if (way.kind === 'launch') return setOpen('runners');
    if (way.kind === 'task') return setOpen('task');
    setOpen(null);
    void send({ ids: band.ids, way }, async (key) => sent(await api.sendPoints(task, { key, ids: band.ids, way })));
  };
  const start = (runner: RunnerChoice) => {
    const project = read.data?.project_id;
    if (project === undefined) return;
    setOpen(null);
    void send({ ids: band.ids, runner: runner.id }, async (key) => {
      const post = async (confirmed: boolean) => {
        const { id, revision } = runner;
        const own = confirmed ? (confirmedKeys.current.get(key) ?? newKey()) : key;
        if (confirmed) confirmedKeys.current.set(key, own);
        await api.startTask(task, { key: own, runner: id, revision, project, confirmed, points: band.ids, agent_review: null });
      };
      try {
        await confirmedStart(runner.confirm, (confirm, why) => ask(startSpec(words, confirm, why, runner.name)), post);
        go(href('tasks', task));
      } catch (error) {
        if (!(error instanceof Cancelled)) throw error;
      }
    });
  };
  const create = (name: string) => {
    const body = { ids: band.ids, title: name.trim() === '' ? null : name.trim() };
    void send(body, async (key) => {
      const moved = await api.pointsToTask(task, { key, ...body });
      go(href('tasks', moved.task));
    });
  };

  const off = !online || busy || stale;
  const blocked = band.way.kind === 'launch' && !startable;
  return (
    <>
      <span className="meta">{blocked ? t('points.no_launch') : band.detail}</span>
      {problem && !open ? (
        <Notice tone="danger" icon="triangle-alert">
          {problem}
        </Notice>
      ) : null}
      <div className="pt-send">
        <Button tone="primary" className="grow" disabled={off || blocked} onClick={() => take(band.way)}>
          <Icon name={busy ? 'loader-circle' : 'send'} size={18} />
          {band.button}
        </Button>
        <button type="button" className="pt-other" aria-label={band.other} title={band.other} disabled={off} onClick={() => setOpen('ways')}>
          <Icon name="chevron-down" size={20} />
        </button>
      </div>
      {open === 'ways' ? (
        <Sheet labelledBy={title} onClose={close}>
          <div className="writing-head">
            <h2 id={title}>{band.other}</h2>
            <IconButton icon="x" label={t('common.close')} onClick={close} data-first />
          </div>
          <div className="pt-choices">
            {band.choices
              .filter((choice) => startable || choice.way.kind !== 'launch')
              .map((choice) => (
              <button type="button" key={choice.label} disabled={!online} onClick={() => take(choice.way)}>
                <strong>{choice.label}</strong>
                <span className="meta">{choice.detail}</span>
              </button>
            ))}
          </div>
        </Sheet>
      ) : null}
      {open === 'runners' && read.data ? (
        <Sheet labelledBy={title} onClose={close}>
          <div className="writing-head">
            <h2 id={title}>{t('task.who')}</h2>
            <IconButton icon="x" label={t('common.close')} onClick={close} data-first />
          </div>
          <Runners task={read.data} start={start} />
        </Sheet>
      ) : null}
      {open === 'task' && band.to_task ? <ToTask form={band.to_task} busy={busy} problem={problem} create={create} onClose={close} /> : null}
      {sheet}
    </>
  );
}
