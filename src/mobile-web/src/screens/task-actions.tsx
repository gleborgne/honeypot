// Pause, resume, start, end, close, put aside, pin and delete a task: from its header, or from its card on the Board.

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
import { go, href } from '../state/router';
import { isToStart, startNext } from '../state/to-start';
import { startSpec } from '../ui/confirm-answer';
import { IconButton, Notice } from '../ui/controls';
import { useOnline } from '../ui/layout';
import { MenuSheet } from '../ui/menu';
import { Sheet, useConfirm } from '../ui/sheet';
import { AddPoint } from './add-point';
import { CreditSheet } from './credit';
import { failure } from './failure';
import { SnoozeSheet, useShelf } from './shelf';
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

type Menu = 'actions' | 'start' | 'delete' | 'snooze' | 'point' | 'credit';

interface MenuOptions {
  /** Shown at once. */
  first: Menu | null;
  /** The title of the menu, where the screen does not name the task. */
  heading: string | null;
  /** Pause and resume are in the menu, not next to it. */
  withPause: boolean;
  /** Shows the task without entering it; `null`: it is on screen. */
  preview?: (() => void) | null;
  /** The task was closed or deleted. */
  gone: () => void;
  /** The menu is over, and has no problem to show. */
  settled?: () => void;
}

/** The menu of a task, and the sheets it leads to. */
function useTaskMenu(task: TaskView, fresh: boolean, { first, heading, withPause, preview = null, gone, settled }: MenuOptions) {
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

  const { shelf } = task;
  const place = useShelf();
  /** What says by itself what it did, at the bottom of the screen. */
  const put = (act: () => void) => {
    act();
    leave();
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
      {menu === 'point' ? <AddPoint first={task.id} fixed onClose={leave} /> : null}
      {menu === 'credit' && task.credit ? (
        <CreditSheet title={task.title} credit={task.credit} send={(body) => api.taskCredit(task.id, body)} onClose={leave} />
      ) : null}
      {menu === 'snooze' ? (
        <SnoozeSheet
          title={task.title}
          shelf={shelf}
          choose={(choice) => {
            place.snooze(task.id, choice);
            leave();
          }}
          onClose={leave}
        />
      ) : null}
      {menu === 'start' ? (
        <Sheet labelledBy={title} onClose={leave}>
          <h2 id={title} className="sheet-title">
            {t('task.who')}
          </h2>
          <Runners task={task} start={start} />
          <button type="button" className="btn btn-secondary" data-first onClick={leave}>
            {t('common.cancel')}
          </button>
        </Sheet>
      ) : null}
      {menu === 'actions' ? (
        <MenuSheet
          title={heading ?? t('task.actions')}
          detail={heading ? task.project : null}
          groups={[
            [
              task.credit !== null && { icon: 'gauge', label: t('credit.go_on'), hint: task.credit.title, more: true, act: () => setMenu('credit') },
              shelf.can_reopen && { icon: 'archive-restore', label: t('shelf.reopen'), hint: t('shelf.reopen_hint'), act: () => put(() => place.reopen(task.id)) },
              task.can_start &&
                (task.execution === null
                  ? { icon: 'play', label: t('task.start'), more: true, act: () => setMenu('start') }
                  : { icon: 'rotate-ccw', label: t('task.restart'), hint: t('task.restart_hint'), more: true, act: () => setMenu('start') }),
              withPause && task.can_pause && { icon: 'pause', label: t('task.pause'), act: () => void control('pause') },
              withPause && task.can_resume && { icon: 'play', label: t('task.resume'), act: () => void control('resume') },
            ],
            [
              preview !== null && { icon: 'eye', label: t('board.preview_task'), act: () => put(preview) },
              { icon: 'pencil', label: t('request_edit.open'), act: () => put(() => go(href('tasks', task.id, 'request'))) },
              { icon: 'sticky-note-plus', label: t('add.point_here'), act: () => setMenu('point') },
              shelf.can_pin && { icon: 'pin', label: t('shelf.pin'), hint: t('shelf.pin_hint'), act: () => put(() => place.pin(task.id, true)) },
              shelf.can_unpin && { icon: 'pin-off', label: t('shelf.unpin'), act: () => put(() => place.pin(task.id, false)) },
              shelf.snooze.length > 0 && { icon: 'alarm-clock', label: t('shelf.snooze'), hint: t('shelf.snooze_hint'), more: true, act: () => setMenu('snooze') },
              shelf.can_wake && { icon: 'archive-restore', label: t('shelf.wake'), act: () => put(() => place.wake(task.id)) },
            ],
            [
              task.can_cancel && { icon: 'circle-x', label: t('task.cancel'), act: () => void end('cancel') },
              task.can_close && { icon: 'archive', label: t('task.close'), act: () => void end('close') },
              task.can_end_and_close && { icon: 'archive', label: t('task.end_and_close'), act: () => void end('end_and_close') },
              { icon: 'trash-2', label: t('task.delete'), danger: true, act: () => setMenu('delete') },
            ],
          ]}
          onClose={leave}
        />
      ) : null}
      {sheet}
    </>
  );
  return { open: () => setMenu('actions'), control, disabled: !online || !fresh || busy, problem, sheets };
}

/** In the header of a task. */
export function TaskActions({ task, fresh }: { task: TaskView; fresh: boolean }) {
  const { t } = useWords();
  // Made from a proposal to be started: who does it is asked at once.
  const [first] = useState<Menu | null>(() => (task.can_start && isToStart(task.id) ? 'start' : null));
  useEffect(() => startNext(null), []);
  const { open, control, disabled, problem, sheets } = useTaskMenu(task, fresh, {
    first,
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

function LoadedMenu({ task, fresh, preview, onClose }: { task: TaskView; fresh: boolean; preview: () => void; onClose: () => void }) {
  const { problem, sheets } = useTaskMenu(task, fresh, {
    first: 'actions',
    heading: task.title,
    withPause: true,
    preview,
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
export function CardMenu({ id, preview, onClose }: { id: string; preview: () => void; onClose: () => void }) {
  const words = useWords();
  const { t } = words;
  const task = useResource(`task:${id}`, () => api.task(id));
  // What was kept of an older visit may offer what is over. Once shown, the menu stays: a deleted
  // task can no longer be read, and there may be something left to say about it.
  const [ready, setReady] = useState(false);
  useEffect(() => {
    if (task.fresh) setReady(true);
  }, [task.fresh]);
  if (ready && task.data) return <LoadedMenu task={task.data} fresh={task.fresh} preview={preview} onClose={onClose} />;
  return (
    <Said title={task.data?.title ?? t('task.actions')} onClose={onClose}>
      {task.error ? <Problem>{failure(words, task.error)}</Problem> : <p role="status">{t('common.loading')}</p>}
    </Said>
  );
}
