// One change on the sheet of a project: asked about when it acts outside the PC, sent once even when
// its answer is lost, and said at the bottom of the screen.

import { useRef, useState } from 'react';
import { Cancelled, confirmedStart } from '../api/answer';
import { api } from '../api/client';
import { ApiError, pairingId } from '../api/http';
import { newKey } from '../api/key';
import type { Confirm } from '../api/types/Confirm';
import type { ProjectChange } from '../api/types/ProjectChange';
import type { ProjectChanged } from '../api/types/ProjectChanged';
import { useWords } from '../i18n/strings';
import { refresh } from '../state/resource';
import { tell, type Told } from '../state/told';
import { startSpec } from '../ui/confirm-answer';
import { useOnline } from '../ui/layout';
import { useConfirm, type ConfirmSpec } from '../ui/sheet';
import { failure } from './failure';

interface Options {
  /** Asked before anything is sent, which then says yes. */
  first?: ConfirmSpec;
  /** What starts, and what it asks for by itself. */
  runner?: { name: string; confirm: Confirm | null };
  said?: Told;
}

/** `change` gives `null` when it did not go. */
export function useProjectChange(project: string) {
  const words = useWords();
  const online = useOnline();
  const { sheet, ask } = useConfirm(!online);
  const [busy, setBusy] = useState(false);
  // A change whose answer never came is sent again with its key. Another pairing knows no key.
  const keys = useRef(new Map<string, string>());

  const send = async (what: ProjectChange, confirmed: boolean): Promise<ProjectChanged> => {
    const name = JSON.stringify([pairingId(), what, confirmed]);
    const key = keys.current.get(name) ?? newKey();
    keys.current.set(name, key);
    try {
      const done = await api.changeProject(project, { key, confirmed, change: what });
      keys.current.delete(name);
      return done;
    } catch (error) {
      if (error instanceof ApiError) keys.current.delete(name);
      throw error;
    }
  };

  const change = async (what: ProjectChange, { first, runner, said }: Options = {}): Promise<ProjectChanged | null> => {
    if (first && !(await ask(first))) return null;
    setBusy(true);
    try {
      const done = first
        ? await send(what, true)
        : await confirmedStart(
            runner?.confirm ?? null,
            (confirm, why) => ask(startSpec(words, confirm, why, runner?.name ?? '')),
            (confirmed) => send(what, confirmed),
          );
      if (done.warning) tell({ text: done.warning, failed: true });
      else if (said) tell(said);
      return done;
    } catch (error) {
      if (!(error instanceof Cancelled)) tell({ text: failure(words, error as Error), failed: true });
      return null;
    } finally {
      setBusy(false);
      refresh();
    }
  };
  return { change, disabled: busy || !online, sheet };
}
