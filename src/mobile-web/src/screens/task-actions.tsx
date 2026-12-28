// Pause, resume, start, end, close and delete a task: from its header, or from its card on the Board.

import { useEffect, useId, useRef, useState, type ReactNode } from 'react';
import { Cancelled, confirmedStart } from '../api/answer';
import { api } from '../api/client';
import { ApiError, pairingId } from '../api/http';
import { newKey } from '../api/key';
import type { ControlKind } from '../api/types/ControlKind';
import type { RunnerChoice } from '../api/types/RunnerChoice';
import type { TaskView } from '../api/types/TaskView';
import { useWords } from '../i18n/strings';
import { refresh, useResource } from '../state/resource';
import { go } from '../state/router';
import { startSpec } from '../ui/confirm-answer';
import { Button, IconButton, Notice } from '../ui/controls';
import { useOnline } from '../ui/layout';
import { Sheet, useConfirm } from '../ui/sheet';
import { failure } from './failure';
import { TaskDelete } from './task-delete';

export function Runners({ task, start }: { task: TaskView; start: (runner: RunnerChoice) => void }) {
  const { t } = useWords();
  // Read for this task: what would run covers the projects linked to it.
  const runners = useResource(`runners:${task.id}`, () => api.taskRunners(task.id));
  if (!runners.data) return <p className="subtle">{runners.error?.message ?? t('common.loading')}</p>;
  if (!runners.data.length) return <p className="subtle">{t('new.no_runner')}</p>;
  return (
    <div className="list">
      {runners.data.map((runner) => (
        <button type="button" className="row-card" key={runner.id} onClick={() => start(runner)}>
          <span className="stack grow">
            <strong>{runner.name}</strong>
            <span className="subtle">{runner.description}</span>
          </span>
        </button>
      ))}
    </div>
  );
}

/** What ends something, asked about first. */
type Ending = 'cancel' | 'close' | 'end_and_close';

type Menu = 'actions' | 'start' | 'delete';

interface MenuOptions {
  /** Shown at once. */
  first: Menu | null;
  /** The title of the menu, where the screen does not name the task. */
  heading: string | null;
  /** Pause and resume are in the menu, not next to it. */
  withPause: boolean;
  /** The task was closed or deleted. */
  gone: () => void;
  /** The menu is over, and has no problem to show. */
  settled?: () => void;
}

/** The menu of a task, and the sheets it leads to. */
function useTaskMenu(task: TaskView, fresh: boolean, { first, heading, withPause, gone, settled }: MenuOptions) {
  const words = useWords();
  const { t } = words;
  const online = useOnline();
  const title = useId();
  const { sheet, ask, dismiss } = useConfirm(!online || !fresh);
  const [menu, setMenu] = useState<Menu | null>(first);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  // A start whose answer never came is tried again with its key; one the PC answered has none
  // left. A key belongs to the run on screen then: once another one shows up, the next start is new.
  const keys = useRef(new Map<string, { key: string; by: string }>());

  // A sheet about something the task no longer offers closes.
  const asking = useRef<Ending | 'start' | null>(null);
  useEffect(() => {
    const about = asking.current;
    if (!fresh || !about) return;
    const offered = { cancel: task.can_cancel, close: task.can_close, end_and_close: task.can_end_and_close, start: task.can_start };
    if (!offered[about]) dismiss();
  }, [fresh, task.can_cancel, task.can_close, task.can_end_and_close, task.can_start, dismiss]);

  // What was asked about a run, or in a project, does not hold for another one.
  // Not on the first draw: that would close a menu opened right then.
  const about = `${task.execution}:${task.project_id}`;
  const shown = useRef(about);
  useEffect(() => {
    if (shown.current === about) return;
    shown.current = about;
    dismiss();
    setMenu(null);
    settled?.();
    // Only another run or another project ends the menu.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [about, dismiss]);

  const leave = () => {
    setMenu(null);
    settled?.();
  };

  const run = async (act: () => Promise<void>) => {
    setMenu(null);
    setBusy(true);
    setProblem(null);
    try {
      await act();
      settled?.();
    } catch (error) {
      if (error instanceof Cancelled) settled?.();
      else setProblem(failure(words, error as Error));
    } finally {
      setBusy(false);
      refresh();
    }
  };
  const control = (action: ControlKind) => run(() => api.control(task.id, { action, confirmed: false, execution: task.execution }));

  /** Sent only after the human said yes to the sheet, about the run they were shown. */
  const end = async (action: Ending) => {
    setMenu(null);
    const shown = task.execution;
    asking.current = action;
    const yes = await ask({
      title: t(`confirm.${action}_title`),
      text: t(`confirm.${action}_text`),
      command: task.title,
      safe: t(`confirm.${action}_keep`),
      button: t(`confirm.${action}_button`),
    });
    asking.current = null;
    if (!yes) {
      settled?.();
      return;
    }
    await run(async () => {
      await api.control(task.id, { action, confirmed: true, execution: shown });
      if (action !== 'cancel') gone();
    });
  };

  const start = (runner: RunnerChoice) => {
    // Another pairing: the PC would not know the keys, and the start in doubt may have worked.
    if ([...keys.current.values()].some((kept) => kept.by !== pairingId())) {
      keys.current.clear();
      setMenu(null);
      setProblem(t('write.check_board'));
      return;
    }
    const send = async (confirmed: boolean) => {
      const name = `${about}:${runner.id}:${runner.revision}:${confirmed}`;
      const kept = keys.current.get(name) ?? { key: newKey(), by: pairingId() };
      keys.current.set(name, kept);
      try {
        // The project on screen: the runners may already be those of another one.
        const { id, revision } = runner;
        await api.startTask(task.id, { key: kept.key, runner: id, revision, project: task.project_id, confirmed, points: [], agent_review: null });
      } catch (error) {
        if (error instanceof ApiError) keys.current.delete(name);
        throw error;
      }
      keys.current.delete(name);
    };
    const yes = (spec: Parameters<typeof ask>[0]) => {
      asking.current = 'start';
      return ask(spec).finally(() => (asking.current = null));
    };
    void run(() => confirmedStart(runner.confirm, (confirm, why) => yes(startSpec(words, confirm, why, runner.name)), send));
  };

  const sheets: ReactNode = (
    <>
      {menu === 'delete' ? <TaskDelete id={task.id} blocked={!online} onClose={leave} onDeleted={gone} /> : null}
      {menu === 'actions' || menu === 'start' ? (
        <Sheet labelledBy={title} onClose={leave}>
          <h2 id={title} className="sheet-title">
            {menu === 'start' ? t('task.who') : (heading ?? t('task.actions'))}
          </h2>
          {menu === 'start' ? (
            <Runners task={task} start={start} />
          ) : (
            <div className="sheet-buttons">
              {task.can_start ? (
                <Button tone="primary" onClick={() => setMenu('start')}>
                  {t('task.start')}
                </Button>
              ) : null}
              {withPause && task.can_pause ? <Button onClick={() => void control('pause')}>{t('task.pause')}</Button> : null}
              {withPause && task.can_resume ? <Button onClick={() => void control('resume')}>{t('task.resume')}</Button> : null}
              {task.can_cancel ? (
                <Button onClick={() => void end('cancel')}>
                  {t('task.cancel')}
                </Button>
              ) : null}
              {task.can_close ? (
                <Button onClick={() => void end('close')}>{t('task.close')}</Button>
              ) : null}
              {task.can_end_and_close ? (
                <Button onClick={() => void end('end_and_close')}>{t('task.end_and_close')}</Button>
              ) : null}
              <Button tone="danger-outline" onClick={() => setMenu('delete')}>
                {t('task.delete')}
              </Button>
            </div>
          )}
          <button type="button" className="btn btn-secondary" data-first onClick={leave}>
            {t('common.cancel')}
          </button>
        </Sheet>
      ) : null}
      {sheet}
    </>
  );
  return { open: () => setMenu('actions'), control, disabled: !online || !fresh || busy, problem, sheets };
}

/** In the header of a task. */
export function TaskActions({ task, fresh }: { task: TaskView; fresh: boolean }) {
  const { t } = useWords();
  const { open, control, disabled, problem, sheets } = useTaskMenu(task, fresh, {
    first: null,
    heading: null,
    withPause: false,
    // Nothing is left to do on this page.
    gone: () => go('#/'),
  });
  return (
    <>
      {task.can_pause ? <IconButton icon="pause" label={t('task.pause')} disabled={disabled} onClick={() => void control('pause')} /> : null}
      {task.can_resume ? <IconButton icon="play" label={t('task.resume')} disabled={disabled} onClick={() => void control('resume')} /> : null}
      <IconButton icon="ellipsis" label={t('task.actions')} disabled={disabled} onClick={open} />
      {sheets}
      {problem ? (
        <div className="head-problem">
          <Notice tone="danger" icon="triangle-alert">
            {problem}
          </Notice>
        </div>
      ) : null}
    </>
  );
}

/** A sheet that only says something, with its way out. */
function Said({ title, children, onClose }: { title: string; children: ReactNode; onClose: () => void }) {
  const { t } = useWords();
  const id = useId();
  return (
    <Sheet labelledBy={id} onClose={onClose}>
      <h2 id={id} className="sheet-title">
        {title}
      </h2>
      {children}
      <button type="button" className="btn btn-secondary" data-first onClick={onClose}>
        {t('common.close')}
      </button>
    </Sheet>
  );
}

function Problem({ children }: { children: ReactNode }) {
  return (
    <Notice tone="danger" icon="triangle-alert">
      {children}
    </Notice>
  );
}

function LoadedMenu({ task, fresh, onClose }: { task: TaskView; fresh: boolean; onClose: () => void }) {
  const { problem, sheets } = useTaskMenu(task, fresh, {
    first: 'actions',
    heading: task.title,
    withPause: true,
    // The Board is read again, and stays.
    gone: () => undefined,
    settled: onClose,
  });
  return (
    <>
      {sheets}
      {problem ? (
        <Said title={task.title} onClose={onClose}>
          <Problem>{problem}</Problem>
        </Said>
      ) : null}
    </>
  );
}

/** From a card of the Board: what the task offers is read first, the Board does not say it. */
export function CardMenu({ id, onClose }: { id: string; onClose: () => void }) {
  const words = useWords();
  const { t } = words;
  const task = useResource(`task:${id}`, () => api.task(id));
  // What was kept of an older visit may offer what is over. Once shown, the menu stays: a deleted
  // task can no longer be read, and there may be something left to say about it.
  const [ready, setReady] = useState(false);
  useEffect(() => {
    if (task.fresh) setReady(true);
  }, [task.fresh]);
  if (ready && task.data) return <LoadedMenu task={task.data} fresh={task.fresh} onClose={onClose} />;
  return (
    <Said title={task.data?.title ?? t('task.actions')} onClose={onClose}>
      {task.error ? <Problem>{failure(words, task.error)}</Problem> : <p role="status">{t('common.loading')}</p>}
    </Said>
  );
}
