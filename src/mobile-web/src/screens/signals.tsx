import type { TaskRow } from '../api/types/TaskRow';

export function Signals({ row }: { row: TaskRow }) {
  return (
    <>
      {row.warning && <span className="gl-small gl-mood-alert signal">{row.warning}</span>}
      {row.parallel && <span className="gl-small signal">{row.parallel}</span>}
    </>
  );
}
