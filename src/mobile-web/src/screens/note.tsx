// The card of a batch, corrected by the person or written again by the concierge.

import { useId, useState } from 'react';
import { api } from '../api/client';
import type { BatchView } from '../api/types/BatchView';
import type { NoteDraftView } from '../api/types/NoteDraftView';
import { useWords } from '../i18n/strings';
import { Button } from '../ui/controls';
import { Icon } from '../ui/icons';
import { Sheet, useConfirm } from '../ui/sheet';
import { useDoing } from './doing';

export function NoteTools({ batch, task }: { batch: BatchView; task: string }) {
  const { t } = useWords();
  const { run, disabled } = useDoing();
  const { sheet, ask } = useConfirm(disabled);
  const [draft, setDraft] = useState<NoteDraftView | null>(null);
  const [redoing, setRedoing] = useState(false);
  const { redo } = batch;

  const open = async () => {
    const read = await run(() => api.noteDraft(task, batch.id));
    if (read) setDraft(read.value);
  };
  const again = async () => {
    if (!redo) return;
    const { erases } = redo;
    if (erases && !(await ask({ title: redo.title, text: erases.text, safe: erases.keep, button: erases.redo }))) return;
    setRedoing(true);
    await run(() => api.redoNote(task, batch.id, erases !== null), t('logbook.redone'));
    setRedoing(false);
  };

  return (
    <>
      {redoing && !batch.writing ? (
        <span className="gl-small" role="status">
          {t('logbook.redoing')}
        </span>
      ) : null}
      <div className="buttons lb-tools">
        <Button disabled={disabled} onClick={() => void open()}>
          <Icon name="pencil" size={16} /> {batch.write}
        </Button>
        {redo ? (
          <Button disabled={disabled} onClick={() => void again()}>
            <Icon name="rotate-ccw" size={16} /> {redo.title}
          </Button>
        ) : null}
      </div>
      {sheet}
      {draft ? <NoteSheet title={batch.write} draft={draft} task={task} batch={batch.id} onClose={() => setDraft(null)} /> : null}
    </>
  );
}

function NoteSheet({ title, draft, task, batch, onClose }: {
  title: string; draft: NoteDraftView; task: string; batch: string; onClose: () => void;
}) {
  const { t } = useWords();
  const id = useId();
  const { run, disabled } = useDoing();
  const [done, setDone] = useState(draft.done.text);
  const [left, setLeft] = useState(draft.left.text);
  const [now, setNow] = useState(draft.now?.text ?? null);
  const save = async () => {
    if (await run(() => api.writeNote(task, batch, { done, left, now }), t('logbook.saved'))) onClose();
  };
  return (
    <Sheet labelledBy={id} onClose={onClose}>
      <form
        className="stacked"
        onSubmit={(event) => {
          event.preventDefault();
          if (!disabled) void save();
        }}
      >
        <h2 id={id} className="sheet-title">
          {title}
        </h2>
        <p className="gl-small">{t('logbook.one_line')}</p>
        <label className="labelled">
          {draft.done.label}
          <textarea className="field" rows={4} data-first value={done} onChange={(event) => setDone(event.target.value)} />
        </label>
        <label className="labelled">
          {draft.left.label}
          <textarea className="field" rows={2} value={left} onChange={(event) => setLeft(event.target.value)} />
        </label>
        {draft.decide ? (
          <dl className="lb-rows">
            <div>
              <dt>{draft.decide.label}</dt>
              {draft.decide.questions.map((question, index) => (
                <dd key={index}>
                  {question.text} <span className="gl-small">{question.why}</span>
                </dd>
              ))}
            </div>
          </dl>
        ) : null}
        {draft.now ? (
          <label className="labelled">
            {draft.now.label}
            <input type="text" className="field" value={now ?? ''} onChange={(event) => setNow(event.target.value)} />
          </label>
        ) : null}
        <div className="sheet-buttons">
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <button type="submit" className="btn btn-primary" disabled={disabled}>
            {draft.save}
          </button>
        </div>
      </form>
    </Sheet>
  );
}
