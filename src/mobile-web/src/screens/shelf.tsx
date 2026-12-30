// Where a task is put on the Board: aside for a while, pinned, reopened. Said at the bottom of the
// screen, with the way back.

import { api } from '../api/client';
import type { ShelfView } from '../api/types/ShelfView';
import type { SnoozeChoice } from '../api/types/SnoozeChoice';
import { useWords } from '../i18n/strings';
import { refresh } from '../state/resource';
import { tell } from '../state/told';
import { MenuSheet } from '../ui/menu';
import { failure } from './failure';

export function useShelf() {
  const words = useWords();
  const { t } = words;
  const run = async (act: () => Promise<void>, text: string | null, undo: (() => void) | null = null) => {
    try {
      await act();
      tell(text === null ? null : { text, undo });
    } catch (error) {
      tell({ text: failure(words, error as Error), failed: true });
    } finally {
      refresh();
    }
  };
  const wake = (task: string, text: string | null = t('shelf.awake')) => void run(() => api.snooze(task, null), text);
  const pin = (task: string, on: boolean, back = true) =>
    void run(() => api.pin(task, on), back ? t(on ? 'shelf.pinned' : 'shelf.unpinned') : null, () => pin(task, !on, false));
  return {
    snooze: (task: string, { hours, label }: SnoozeChoice) =>
      void run(() => api.snooze(task, hours), t('shelf.snoozed', { time: label }), () => wake(task, null)),
    wake: (task: string) => wake(task),
    pin: (task: string, on: boolean) => pin(task, on),
    reopen: (task: string) => void run(() => api.reopen(task), t('shelf.reopened')),
  };
}

/** For how long: each choice says when the task comes back. */
export function SnoozeSheet({ title, shelf, choose, onClose }: {
  title: string;
  shelf: ShelfView;
  choose: (choice: SnoozeChoice) => void;
  onClose: () => void;
}) {
  const { t } = useWords();
  return (
    <MenuSheet
      title={t('shelf.snooze_title')}
      detail={title}
      groups={[shelf.snooze.map((choice) => ({ icon: 'alarm-clock', label: choice.label, side: choice.back, act: () => choose(choice) }))]}
      note={t('shelf.snooze_note')}
      onClose={onClose}
    />
  );
}
