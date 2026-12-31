import type { TaskRow } from '../api/types/TaskRow';
import { useWords } from '../i18n/strings';
import { Icon } from '../ui/icons';

/** On a pinned task that is shown elsewhere than among the pinned ones. */
export function Pinned() {
  const { t } = useWords();
  return (
    <span className="pinned-mark">
      <Icon name="pin" size={14} />
      <span className="sr-only">{t('shelf.pinned')}</span>
    </span>
  );
}

export function Signals({ row }: { row: TaskRow }) {
  return (
    <>
      {row.warning && <span className="gl-small gl-mood-alert signal">{row.warning}</span>}
      {row.parallel && <span className="gl-small signal">{row.parallel}</span>}
    </>
  );
}
