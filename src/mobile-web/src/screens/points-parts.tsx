// What the screens of the points share: the icon of a state, a row, what was just done, and the
// sheets where a point is written.

import { useEffect, useId, useRef, useState, type ReactNode } from 'react';
import { newKey } from '../api/key';
import type { ImageBody } from '../api/types/ImageBody';
import type { PointFormView } from '../api/types/PointFormView';
import type { PointMark } from '../api/types/PointMark';
import type { PointRowView } from '../api/types/PointRowView';
import { useWords } from '../i18n/strings';
import { blank, edit, type Draft } from '../state/draft';
import { refused, said, say } from '../state/points-done';
import { refresh } from '../state/resource';
import { href } from '../state/router';
import { useStore, type Store } from '../state/store';
import { Button, IconButton, Notice } from '../ui/controls';
import { Icon, type IconName } from '../ui/icons';
import { useOnline } from '../ui/layout';
import { PointPhotos } from '../ui/point-photos';
import { Sheet } from '../ui/sheet';
import { failure } from './failure';
import { Undo } from './since';

const MARKS: Record<PointMark, IconName> = {
  to_check: 'circle-question-mark',
  to_resume: 'circle',
  sent: 'send',
  doing: 'loader-circle',
  available: 'circle',
  good: 'check',
  dropped: 'x',
  private: 'lock',
};

export function rowHref(task: string, row: PointRowView): string {
  return row.key.kind === 'shared'
    ? href('tasks', task, 'points', String(row.key.id))
    : href('tasks', task, 'points', 'private', row.key.id);
}

/** The box of a point that can leave. */
export interface Tick {
  on: boolean;
  set: (on: boolean) => void;
}

export function PointRow({ task, row, tick = null, cancel = null }: {
  task: string;
  row: PointRowView;
  tick?: Tick | null;
  /** Takes back "leaves with the next batch". */
  cancel?: (() => void) | null;
}) {
  const online = useOnline();
  const line = row.line ?? row.place;
  return (
    <li className="pt">
      {tick && row.tick ? (
        <label className="pt-box">
          <input type="checkbox" aria-label={row.tick} checked={tick.on} onChange={(event) => tick.set(event.target.checked)} />
          <span aria-hidden="true">{tick.on ? <Icon name="check" size={14} /> : null}</span>
        </label>
      ) : (
        <span className={`pt-mark pt-${row.mark}`} aria-hidden="true">
          <Icon name={MARKS[row.mark]} size={18} />
        </span>
      )}
      <a className="pt-open" href={rowHref(task, row)}>
        <span className="pt-text">
          <span>
            {row.number === null ? null : <span className="pt-number">{row.number}</span>}
            {row.title}
            <span className="sr-only">, {row.state}</span>
          </span>
          {line ? <span className="meta">{line}</span> : null}
        </span>
        {row.side ? <span className="meta pt-side">{row.side}</span> : <Icon name="chevron-right" size={18} />}
      </a>
      {row.leaves ? (
        <span className="pt-leaves">
          <span className="meta">{row.leaves}</span>
          {cancel && row.cancel ? (
            <button type="button" className="link-btn" disabled={!online} onClick={cancel}>
              {row.cancel}
            </button>
          ) : null}
        </span>
      ) : null}
    </li>
  );
}

/** A card of rows. */
export function PointCard({ children }: { children: ReactNode }) {
  return <ul className="card pt-card">{children}</ul>;
}

/** What was just done on a point of this task, at the bottom. `null`: nothing to say. */
export function useSaid(task: string): ReactNode {
  const words = useWords();
  const last = useStore(said);
  const late = useStore(refused);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => setProblem(null), [last]);
  const mine = last?.task === task ? last : null;
  if (!mine && !problem && !late) return null;
  const undo = async () => {
    if (!mine?.undo) return;
    said.set(null);
    try {
      await mine.undo();
      if (mine.undone) say({ task, text: mine.undone, label: null, undo: null, undone: null });
    } catch (error) {
      setProblem(failure(words, error as Error));
    } finally {
      refresh();
    }
  };
  const why = problem ?? (late ? failure(words, late) : null);
  return (
    <>
      {why ? (
        <Notice tone="danger" icon="triangle-alert">
          {why}
        </Notice>
      ) : null}
      {mine ? <Undo key={mine.text} text={mine.text} label={mine.label} undo={mine.undo ? () => void undo() : null} /> : null}
    </>
  );
}

/**
 * Sends what was asked. The key stays the same as long as the same thing is sent: a lost answer
 * does not do it twice.
 */
export function useSend() {
  const words = useWords();
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const key = useRef({ of: '', key: '' });
  const send = async (what: unknown, act: (key: string) => Promise<void>, draft = false): Promise<boolean> => {
    const of = JSON.stringify(what);
    if (key.current.of !== of) key.current = { of, key: newKey() };
    setBusy(true);
    setProblem(null);
    try {
      await act(key.current.key);
      key.current = { of: '', key: '' };
      return true;
    } catch (error) {
      setProblem(failure(words, error as Error, draft));
      return false;
    } finally {
      setBusy(false);
      refresh();
    }
  };
  const forget = () => setProblem(null);
  return { busy, problem, send, forget };
}

/** A sheet with a few words to write, and its one dark button. */
export function PointSheet({ title, placeholder, text, edit, foot, save, busy, problem, done, onClose, optional = false, waiting = false, photos, top, also = null, children }: {
  title: string;
  placeholder: string;
  text: string;
  edit: (text: string) => void;
  foot: string;
  save: string;
  busy: boolean;
  problem: string | null;
  done: () => void;
  onClose: () => void;
  /** It can go without a word. */
  optional?: boolean;
  /** Something is not ready to go yet. */
  waiting?: boolean;
  /** Under the words. */
  photos?: ReactNode;
  /** Over the words. */
  top?: ReactNode;
  /** Does more than `save`, and becomes the dark button. */
  also?: { label: string; act: () => void } | null;
  /** Between the words and what they become. */
  children?: ReactNode;
}) {
  const { t } = useWords();
  const online = useOnline();
  const id = useId();
  const ready = online && !busy && !waiting && (optional || text.trim() !== '');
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
        {top}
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
        {photos}
        {children}
        <p className="meta">{foot}</p>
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
        <div className="buttons">
          <Button tone={also ? 'secondary' : 'primary'} type="submit" disabled={!ready}>
            {busy ? <Icon name="loader-circle" size={18} /> : null}
            {save}
          </Button>
          {also ? (
            <Button tone="primary" className="wide" disabled={!ready} onClick={also.act}>
              <Icon name="send" size={18} />
              {also.label}
            </Button>
          ) : null}
        </div>
      </form>
    </Sheet>
  );
}

/** What a form sends: the words, the pictures it keeps and those it adds. */
export interface Written {
  text: string;
  keep: string[];
  images: ImageBody[];
}

/** "Do again", or a change of the text. `add`: new photos can be taken. */
export function FormSheet({ form, add = false, keepIn = null, busy, problem, done, onClose }: {
  form: PointFormView;
  /** Where the words and the photos stay when the sheet is closed before they left. */
  keepIn?: Store<Draft> | null;
  add?: boolean;
  busy: boolean;
  problem: string | null;
  done: (written: Written) => void;
  onClose: () => void;
}) {
  const [own] = useState(blank);
  const store = keepIn ?? own;
  const { images, pending, text: typed } = useStore(store);
  const [local, setLocal] = useState(keepIn && typed !== '' ? typed : form.text);
  const [kept, setKept] = useState(form.pictures);
  const text = local;
  const setText = (next: string) => {
    setLocal(next);
    if (keepIn) edit(keepIn, { text: next });
  };
  const written = (): Written => ({ text, keep: kept.map((picture) => picture.file), images: images.map((picture) => picture.body) });
  return (
    <PointSheet
      title={form.title}
      placeholder={form.placeholder}
      text={text}
      edit={setText}
      foot={form.foot}
      save={form.save}
      busy={busy}
      problem={problem}
      done={() => done(written())}
      onClose={onClose}
      // A picture alone says enough.
      optional={add || kept.length + images.length > 0}
      waiting={pending > 0}
      photos={
        <PointPhotos
          store={store}
          words={form.words}
          kept={kept}
          drop={(file) => setKept(kept.filter((picture) => picture.file !== file))}
          add={add}
          busy={busy}
        />
      }
    />
  );
}
