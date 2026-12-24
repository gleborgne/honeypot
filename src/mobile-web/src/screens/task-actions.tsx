// Pause, resume, start and cancel a task.

import { useEffect, useId, useRef, useState } from 'react';
import { Cancelled, confirmedStart } from '../api/answer';
import { api } from '../api/client';
import { ApiError } from '../api/http';
import { newKey } from '../api/key';
import type { ControlKind } from '../api/types/ControlKind';
import type { RunnerChoice } from '../api/types/RunnerChoice';
import type { TaskView } from '../api/types/TaskView';
import { useWords } from '../i18n/strings';
import { refresh, useResource } from '../state/resource';
import { startSpec } from '../ui/confirm-answer';
import { Button, IconButton, Notice } from '../ui/controls';
import { useOnline } from '../ui/layout';
import { Sheet, useConfirm } from '../ui/sheet';
import { failure } from './failure';

function Runners({ task, start }: { task: TaskView; start: (runner: RunnerChoice) => void }) {
  const { t } = useWords();
  const choices = useResource('new-task', api.newTaskChoices);
  const project = choices.data?.projects.find((other) => other.id === task.project_id);
  if (!choices.data) return <p className="subtle">{choices.error?.message ?? t('common.loading')}</p>;
  if (!project?.runners.length) return <p className="subtle">{t('new.no_runner')}</p>;
  return (
    <div className="list">
      {project.runners.map((runner) => (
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

export function TaskActions({ task, fresh }: { task: TaskView; fresh: boolean }) {
  const words = useWords();
  const { t } = words;
  const online = useOnline();
  const title = useId();
  const { sheet, ask, dismiss } = useConfirm(!online || !fresh);
  const [menu, setMenu] = useState<'actions' | 'start' | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  // A start whose answer never came is tried again with its key; one that went through has none
  // left. A key belongs to the run on screen then: once another one shows up, the next start is new.
  const keys = useRef(new Map<string, string>());

  // A sheet about something the task no longer offers closes.
  const asking = useRef<'cancel' | 'start' | null>(null);
  useEffect(() => {
    const about = asking.current;
    if (fresh && ((about === 'cancel' && !task.can_cancel) || (about === 'start' && !task.can_start))) dismiss();
  }, [fresh, task.can_cancel, task.can_start, dismiss]);

  // What was asked about a run does not hold for another one.
  // Not on the first draw: that would close a menu opened right then.
  const shownRun = useRef(task.execution);
  useEffect(() => {
    if (shownRun.current === task.execution) return;
    shownRun.current = task.execution;
    dismiss();
    setMenu(null);
  }, [task.execution, dismiss]);

  const run = async (act: () => Promise<void>) => {
    setMenu(null);
    setBusy(true);
    setProblem(null);
    try {
      await act();
    } catch (error) {
      if (!(error instanceof Cancelled)) setProblem(failure(words, error as Error));
    } finally {
      setBusy(false);
      refresh();
    }
  };
  /** `confirmed` only after the human said yes to the sheet; `execution` is the run they were shown. */
  const control = (action: ControlKind, execution: string | null, confirmed = false) =>
    run(() => api.control(task.id, { action, confirmed, execution }));

  const cancel = async () => {
    setMenu(null);
    const shown = task.execution;
    asking.current = 'cancel';
    const yes = await ask({
      title: t('confirm.cancel_title'),
      text: t('confirm.cancel_text'),
      command: task.title,
      safe: t('confirm.cancel_keep'),
      button: t('confirm.cancel_button'),
    });
    asking.current = null;
    if (yes) await control('cancel', shown, true);
  };

  const start = (runner: RunnerChoice) => {
    const send = async (confirmed: boolean) => {
      const name = `${task.execution}:${runner.id}:${runner.revision}:${confirmed}`;
      const key = keys.current.get(name) ?? newKey();
      keys.current.set(name, key);
      try {
        await api.startTask(task.id, { key, runner: runner.id, revision: runner.revision, confirmed });
      } catch (error) {
        if (error instanceof ApiError && error.code === 'key_reused') keys.current.delete(name);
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

  const disabled = !online || !fresh || busy;
  return (
    <>
      {task.can_pause ? <IconButton icon="pause" label={t('task.pause')} disabled={disabled} onClick={() => void control('pause', task.execution)} /> : null}
      {task.can_resume ? <IconButton icon="play" label={t('task.resume')} disabled={disabled} onClick={() => void control('resume', task.execution)} /> : null}
      {task.can_start || task.can_cancel ? (
        <IconButton icon="ellipsis" label={t('task.actions')} disabled={disabled} onClick={() => setMenu('actions')} />
      ) : null}
      {menu ? (
        <Sheet labelledBy={title} onClose={() => setMenu(null)}>
          <h2 id={title} className="sheet-title">
            {t(menu === 'start' ? 'task.who' : 'task.actions')}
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
              {task.can_cancel ? (
                <Button tone="danger-outline" onClick={() => void cancel()}>
                  {t('task.cancel')}
                </Button>
              ) : null}
            </div>
          )}
          <button type="button" className="btn btn-secondary" data-first onClick={() => setMenu(null)}>
            {t('common.close')}
          </button>
        </Sheet>
      ) : null}
      {sheet}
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
