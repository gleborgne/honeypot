// A choice sent to the PC from the screens of a review and of a team: once, after the confirmation
// it needs, and said as done when somebody answered elsewhere first.

import { useRef, useState, type ReactNode } from 'react';
import { Cancelled, confirmedStart } from '../api/answer';
import { ApiError, mayHaveArrived } from '../api/http';
import { newKey } from '../api/key';
import type { Confirm } from '../api/types/Confirm';
import { useWords } from '../i18n/strings';
import { say } from '../state/points-done';
import { refresh } from '../state/resource';
import { startSpec } from '../ui/confirm-answer';
import { Notice } from '../ui/controls';
import { useOnline } from '../ui/layout';
import { useConfirm } from '../ui/sheet';
import { failure } from './failure';

export interface Act {
  /** What is asked, whole: the same thing asked again keeps its key. */
  what: unknown;
  /** The words of its button. */
  label: string;
  confirm?: Confirm | null;
  /** `text`: what was done, to show. */
  send: (key: string, confirmed: boolean) => Promise<{ text: string } | void>;
}

export interface Acting {
  /** Nothing can be asked now: the PC is away, what is shown is old, or a choice is on its way. */
  blocked: boolean;
  busy: boolean;
  /** Why it did not go. */
  problem: string | null;
  /** Why it did not go, or who answered first. */
  notice: ReactNode;
  sheet: ReactNode;
  /** `null`: not done. */
  act: (asked: Act) => Promise<'done' | 'elsewhere' | null>;
  forget: () => void;
}

/** `fresh`: what the choice is about was read since the last cut. */
export function useActing(task: string, fresh: boolean): Acting {
  const words = useWords();
  const online = useOnline();
  const { sheet, ask } = useConfirm(!online || !fresh);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [elsewhere, setElsewhere] = useState<string | null>(null);
  // Two taps can come before the first one is drawn.
  const running = useRef(false);
  // Those whose answer never came: the PC does them once.
  const keys = useRef(new Map<string, string>());

  const forget = () => {
    setProblem(null);
    setElsewhere(null);
  };
  const act = async ({ what, label, confirm = null, send }: Act): Promise<'done' | 'elsewhere' | null> => {
    if (running.current) return null;
    running.current = true;
    setBusy(true);
    forget();
    try {
      const done = await confirmedStart(
        confirm,
        (asked, why) => ask(startSpec(words, asked, why, label)),
        async (confirmed) => {
          const name = JSON.stringify([what, confirmed]);
          const key = keys.current.get(name) ?? newKey();
          keys.current.set(name, key);
          try {
            const said = await send(key, confirmed);
            keys.current.delete(name);
            return said;
          } catch (error) {
            if (!mayHaveArrived(error)) keys.current.delete(name);
            throw error;
          }
        },
      );
      if (done?.text) say({ task, text: done.text, label: null, undo: null, undone: null });
      return 'done';
    } catch (error) {
      if (error instanceof Cancelled) return null;
      const answered = error instanceof ApiError ? error.body.answered?.sentence : undefined;
      if (answered) setElsewhere(answered);
      else setProblem(failure(words, error as Error));
      return answered ? 'elsewhere' : null;
    } finally {
      running.current = false;
      setBusy(false);
      refresh();
    }
  };

  const notice = elsewhere ? (
    <Notice tone="ok" icon="check">
      {elsewhere}
    </Notice>
  ) : problem ? (
    <Notice tone="danger" icon="triangle-alert">
      {problem}
    </Notice>
  ) : null;
  return { blocked: !online || !fresh || busy, busy, problem, notice, sheet, act, forget };
}

/** Why the buttons above are off, when the PC is away. */
export function Away() {
  const { t } = useWords();
  return useOnline() ? null : <p className="note">{t('offline.no_answer')}</p>;
}
