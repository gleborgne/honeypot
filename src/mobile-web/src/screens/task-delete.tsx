// The sheet that deletes a task: what would be lost first, then the button.

import { useEffect, useId, useState } from 'react';
import { api } from '../api/client';
import { ApiError } from '../api/http';
import type { DeletionView } from '../api/types/DeletionView';
import { useWords } from '../i18n/strings';
import { refresh } from '../state/resource';
import { Button, Disc, Notice } from '../ui/controls';
import { ARM_MS, Sheet } from '../ui/sheet';
import { failure } from './failure';
import { appear } from '../state/appear';

/** `onDeleted`: nothing is left of the task, the sheet is closed. */
export function TaskDelete({ id, blocked, onClose, onDeleted }: { id: string; blocked: boolean; onClose: () => void; onDeleted: () => void }) {
  const words = useWords();
  const { t } = words;
  const title = useId();
  const [view, setView] = useState<DeletionView | null>(null);
  const [look, setLook] = useState(0);
  // The button of a list that has just come ignores taps for a moment.
  const [armed, setArmed] = useState(false);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [warning, setWarning] = useState<string | null>(null);

  useEffect(() => {
    let gone = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    api.deletion(id).then(
      (next) => {
        if (gone) return;
        setView(next);
        timer = setTimeout(() => setArmed(true), ARM_MS);
      },
      (error: Error) => {
        if (!gone) setProblem(failure(words, error));
      },
    );
    return () => {
      gone = true;
      clearTimeout(timer);
    };
    // The words do not change what is read.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [id, look]);

  const leave = () => {
    onClose();
    onDeleted();
    refresh();
  };
  const remove = async (shown: DeletionView) => {
    setBusy(true);
    setProblem(null);
    try {
      const done = await api.deleteTask(id, { token: shown.token, running: shown.running });
      if (done.warning) setWarning(done.warning);
      else leave();
    } catch (error) {
      setProblem(failure(words, error as Error));
      // What would be lost is no longer what was shown: it is read again.
      if (error instanceof ApiError && error.code === 'deletion_unconfirmed') {
        setView(null);
        setArmed(false);
        setLook((count) => count + 1);
      }
    } finally {
      setBusy(false);
    }
  };

  if (warning) {
    return (
      <Sheet labelledBy={title} onClose={leave}>
        <h2 id={title} className="sheet-title">
          {t('task.deleted')}
        </h2>
        <p>{warning}</p>
        <button type="button" className="btn btn-secondary" data-first onClick={leave}>
          {t('task.back')}
        </button>
      </Sheet>
    );
  }
  const ready = view !== null && armed && !busy && !blocked;
  return (
    <Sheet labelledBy={title} onClose={() => (busy ? undefined : onClose())}>
      <Disc icon="triangle-alert" tone="danger" />
      <h2 id={title} className="sheet-title">
        {view?.title ?? t('task.delete')}
      </h2>
      {problem ? (
        <Notice tone="danger" icon="triangle-alert">
          {problem}
        </Notice>
      ) : null}
      {view ? (
        <>
          {view.text.map((line) => (
            <p key={line} ref={appear}>
              {line}
            </p>
          ))}
          {view.lost_title ? (
            <div ref={appear} className="lost-work">
              <p className="strong">{view.lost_title}</p>
              <ul>
                {view.lost.map((work, index) => (
                  <li key={index}>
                    {work.what}
                    <span className="detail">{work.place}</span>
                  </li>
                ))}
              </ul>
              {view.more ? <p>{view.more}</p> : null}
            </div>
          ) : null}
        </>
      ) : problem ? null : (
        <p role="status">{t('task.looking')}</p>
      )}
      <div className="sheet-buttons">
        <button type="button" className="btn btn-secondary" data-first aria-disabled={busy} onClick={() => (busy ? undefined : onClose())}>
          {t('confirm.cancel_keep')}
        </button>
        {view ? (
          <Button tone="danger" aria-disabled={!ready} onClick={() => (ready ? void remove(view) : undefined)}>
            {busy ? t('task.deleting') : view.button}
          </Button>
        ) : null}
      </div>
    </Sheet>
  );
}
