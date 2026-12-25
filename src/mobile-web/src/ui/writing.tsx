// The sheet where a few words are written: another answer, or a comment about a passage.

import { useId } from 'react';
import { useWords } from '../i18n/strings';
import { Button, IconButton, Notice } from './controls';
import { Icon } from './icons';
import { useOnline } from './layout';
import { Sheet } from './sheet';

/** `text` belongs to the caller: closing the sheet does not lose it. */
export function WritingSheet({ title, about, placeholder, send, text, edit, optional = false, busy, blocked = false, problem, look = null, done, onClose }: {
  title: string;
  /** What it is about: the question, or the passage. */
  about: string;
  placeholder: string;
  send: string;
  text: string;
  edit: (text: string) => void;
  /** It can go without a word. */
  optional?: boolean;
  busy: boolean;
  blocked?: boolean;
  problem: string | null;
  /** What it is about changed: the way to see it. The words typed stay with the caller. */
  look?: string | null;
  done: () => void;
  onClose: () => void;
}) {
  const { t } = useWords();
  const online = useOnline();
  const id = useId();
  const ready = online && !blocked && !busy && (optional || text.trim() !== '');
  return (
    <Sheet labelledBy={id} onClose={onClose}>
      <form
        className="writing"
        onSubmit={(event) => {
          event.preventDefault();
          if (ready) done();
        }}
      >
        <div className="writing-head">
          <h2 id={id}>{title}</h2>
          <IconButton icon="x" label={t('common.close')} onClick={onClose} />
        </div>
        <blockquote className="writing-about">{about}</blockquote>
        <textarea
          className="field writing-field"
          rows={3}
          data-first
          aria-label={title}
          placeholder={placeholder}
          value={text}
          readOnly={busy}
          onChange={(event) => edit(event.target.value)}
        />
        {online ? null : (
          <Notice tone="muted" icon="cloud-off">
            {t('offline.no_answer')}
          </Notice>
        )}
        {problem ? (
          <Notice tone="danger" icon="triangle-alert">
            {problem}
          </Notice>
        ) : null}
        {look ? <Button onClick={onClose}>{look}</Button> : null}
        <Button tone="primary" type="submit" disabled={!ready}>
          {busy ? <Icon name="loader-circle" size={18} /> : null}
          {send}
        </Button>
      </form>
    </Sheet>
  );
}
