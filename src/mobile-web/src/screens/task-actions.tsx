// Pause, resume, start and cancel a task.

import { useId, useRef, useState } from 'react';
import { api } from '../api/client';
import { newKey } from '../api/key';
import type { ControlKind } from '../api/types/ControlKind';
import type { RunnerChoice } from '../api/types/RunnerChoice';
import type { TaskView } from '../api/types/TaskView';
import { useWords } from '../i18n/strings';
import { refresh, useResource } from '../state/resource';
import { Button, IconButton, Notice } from '../ui/controls';
import { useOnline } from '../ui/layout';
import { Sheet, useConfirm } from '../ui/sheet';
import { failure } from './failure';

function Runners({ task, start }: { task: TaskView; start: (runner: RunnerChoice) => void }) {
  const { t } = useWords();
  const choices = useResource('new-task', api.newTaskChoices);
  const project = choices.data?.projects.find((other) => other.name === task.project);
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

export function TaskActions({ task }: { task: TaskView }) {
  const words = useWords();
  const { t } = words;
  const online = useOnline();
  const title = useId();
  const { sheet, ask } = useConfirm();
  const [menu, setMenu] = useState<'actions' | 'start' | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  // Trying the same start again reuses its key.
  const keys = useRef(new Map<string, string>());

  const run = async (act: () => Promise<void>) => {
    setMenu(null);
    setBusy(true);
    setProblem(null);
    try {
      await act();
    } catch (error) {
      setProblem(failure(words, error as Error));
    } finally {
      setBusy(false);
      refresh();
    }
  };
  /** `confirmed` only after the human said yes to the sheet. */
  const control = (action: ControlKind, confirmed = false) => run(() => api.control(task.id, { action, confirmed }));

  const cancel = async () => {
    setMenu(null);
    const yes = await ask({
      title: t('confirm.cancel_title'),
      text: t('confirm.cancel_text'),
      command: task.title,
      safe: t('confirm.cancel_keep'),
      button: t('confirm.cancel_button'),
    });
    if (yes) await control('cancel', true);
  };

  const start = (runner: RunnerChoice) => {
    const key = keys.current.get(runner.id) ?? newKey();
    keys.current.set(runner.id, key);
    void run(() => api.startTask(task.id, { key, runner: runner.id }));
  };

  const disabled = !online || busy;
  return (
    <>
      {task.can_pause ? <IconButton icon="pause" label={t('task.pause')} disabled={disabled} onClick={() => void control('pause')} /> : null}
      {task.can_resume ? <IconButton icon="play" label={t('task.resume')} disabled={disabled} onClick={() => void control('resume')} /> : null}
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
