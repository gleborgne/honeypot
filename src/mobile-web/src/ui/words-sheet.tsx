// One text to write or to change, in a sheet. It stays there when it did not go.

import { useId, useState } from 'react';
import { useWords } from '../i18n/strings';
import { Sheet } from './sheet';

export function WordsSheet({ title, label, first, long = false, disabled, save, onClose }: {
  title: string;
  label: string;
  first: string;
  /** Several lines. */
  long?: boolean;
  disabled: boolean;
  /** Says whether it went. */
  save: (text: string) => Promise<boolean>;
  onClose: () => void;
}) {
  const { t } = useWords();
  const id = useId();
  const [text, setText] = useState(first);
  const ready = !disabled && text.trim() !== '';
  const field = { className: 'field', value: text, 'data-first': true };
  return (
    <Sheet labelledBy={id} onClose={onClose}>
      <form
        className="stacked"
        onSubmit={(event) => {
          event.preventDefault();
          if (ready) void save(text.trim()).then((done) => done && onClose());
        }}
      >
        <h2 id={id} className="sheet-title">
          {title}
        </h2>
        <label className="labelled">
          {label}
          {long ? (
            <textarea rows={4} {...field} onChange={(event) => setText(event.target.value)} />
          ) : (
            <input type="text" {...field} onChange={(event) => setText(event.target.value)} />
          )}
        </label>
        <div className="sheet-buttons">
          <button type="button" className="btn btn-secondary" onClick={onClose}>
            {t('common.cancel')}
          </button>
          <button type="submit" className="btn btn-primary" disabled={!ready}>
            {t('common.save')}
          </button>
        </div>
      </form>
    </Sheet>
  );
}
