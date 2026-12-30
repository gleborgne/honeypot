// One small thing asked of the PC, said at the bottom of the screen once it is done, or why not.

import { useState } from 'react';
import { useWords } from '../i18n/strings';
import { refresh } from '../state/resource';
import { tell, type Told } from '../state/told';
import { useOnline } from '../ui/layout';
import { failure } from './failure';

/** `run` gives what the PC answered, and `null` when it did not go. */
export function useDoing() {
  const words = useWords();
  const online = useOnline();
  const [busy, setBusy] = useState(false);
  const run = async <T,>(act: () => Promise<T>, said: string | Told | null = null): Promise<{ value: T } | null> => {
    setBusy(true);
    try {
      const value = await act();
      if (said !== null) tell(typeof said === 'string' ? { text: said } : said);
      return { value };
    } catch (error) {
      tell({ text: failure(words, error as Error), failed: true });
      return null;
    } finally {
      setBusy(false);
      refresh();
    }
  };
  return { run, disabled: busy || !online };
}
