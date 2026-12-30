// Noting a point from anywhere: the task it is for, then its words.

import { useId, useState, type ReactNode } from 'react';
import { api } from '../api/client';
import { useWords } from '../i18n/strings';
import { blank, type Draft } from '../state/draft';
import { refresh, useResource } from '../state/resource';
import type { Store } from '../state/store';
import { tell } from '../state/told';
import { Icon } from '../ui/icons';
import { MenuSheet } from '../ui/menu';
import { Sheet } from '../ui/sheet';
import { failure } from './failure';
import { NewPoint, type About } from './points-new';

/** With fewer tasks than this, the eye is faster than the keyboard. */
const SEARCHED = 8;

function ChooseTask({ choose, onClose }: { choose: (task: string) => void; onClose: () => void }) {
  const words = useWords();
  const { t } = words;
  const [search, setSearch] = useState('');
  const board = useResource('board', () => api.board());
  const rows = (board.data?.groups ?? []).filter((group) => group.kind !== 'closed').flatMap((group) => group.rows);
  const wanted = search.trim().toLocaleLowerCase();
  const shown = rows.filter((row) => [row.title, row.project].some((text) => text?.toLocaleLowerCase().includes(wanted)));
  const nothing = !board.data ? (board.error ? failure(words, board.error) : t('common.loading')) : shown.length === 0 ? t('board.no_match') : null;
  return (
    <MenuSheet
      title={t('add.which_task')}
      groups={[shown.map((row) => ({ icon: 'list-todo', label: row.title, hint: row.project, act: () => choose(row.id) }))]}
      onClose={onClose}
    >
      {rows.length > SEARCHED ? (
        <input
          type="search"
          className="field"
          aria-label={t('board.search')}
          placeholder={`${t('board.search')}…`}
          value={search}
          onChange={(event) => setSearch(event.target.value)}
        />
      ) : null}
      {nothing ? <p role="status">{nothing}</p> : null}
    </MenuSheet>
  );
}

function Waiting({ children, onClose }: { children: ReactNode; onClose: () => void }) {
  const { t } = useWords();
  const id = useId();
  return (
    <Sheet labelledBy={id} onClose={onClose}>
      <h2 id={id} className="sheet-title">
        {t('add.point_title')}
      </h2>
      {children}
      <button type="button" className="btn btn-secondary" data-first onClick={onClose}>
        {t('common.close')}
      </button>
    </Sheet>
  );
}

/** `first` null: the task is asked for. */
export function AddPoint({ first, about = null, fixed = false, onClose }: {
  first: string | null;
  about?: About | null;
  /** The task is not to be changed. */
  fixed?: boolean;
  onClose: () => void;
}) {
  const [task, setTask] = useState(first);
  const [choosing, setChoosing] = useState(false);
  // Kept while another task is chosen.
  const [draft] = useState(blank);
  if (task === null || choosing) {
    return (
      <ChooseTask
        choose={(id) => {
          setTask(id);
          setChoosing(false);
        }}
        onClose={() => (task === null ? onClose() : setChoosing(false))}
      />
    );
  }
  return <PointOf on={task} about={about} draft={draft} change={fixed ? null : () => setChoosing(true)} onClose={onClose} />;
}

function PointOf({ on, about, draft, change, onClose }: {
  on: string;
  about: About | null;
  draft: Store<Draft>;
  change: (() => void) | null;
  onClose: () => void;
}) {
  const words = useWords();
  const { t } = words;
  const points = useResource(`points:${on}`, () => api.points(on));
  const view = points.data;
  const other = change ? (
    <button type="button" className="point-task" onClick={change}>
      <span className="gl-small">{t('add.task_label')}</span>
      <strong>{view?.task}</strong>
      <span className="gl-small">{t('add.change')}</span>
      <Icon name="chevron-right" size={18} />
    </button>
  ) : null;
  if (!view) {
    return (
      <Waiting onClose={onClose}>
        {points.error ? (
          <>
            <p role="alert">{failure(words, points.error)}</p>
            {other}
          </>
        ) : (
          <p role="status">{t('common.loading')}</p>
        )}
      </Waiting>
    );
  }
  return (
    <NewPoint
      task={on}
      words={view.note}
      about={about}
      keepIn={draft}
      top={other}
      noted={(done) => {
        onClose();
        const { undo } = done;
        const failed = (error: Error) => tell({ text: failure(words, error), failed: true });
        const back = undo ? () => void api.undoPoint(on, undo.call).catch(failed).finally(refresh) : null;
        tell({ text: done.text, label: undo?.label ?? null, undo: back });
      }}
      onClose={onClose}
    />
  );
}
