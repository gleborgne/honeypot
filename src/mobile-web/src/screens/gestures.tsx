// What the reader does with a passage of a document: note it, ask about it, keep it for a review,
// follow it as a point. Each one says what it did, and can be taken back while that is possible.

import { useEffect, useRef, useState, type RefObject } from 'react';
import { api } from '../api/client';
import { newKey } from '../api/key';
import type { GestureKind } from '../api/types/GestureKind';
import type { GestureView } from '../api/types/GestureView';
import type { ReactedView } from '../api/types/ReactedView';
import { useWords } from '../i18n/strings';
import { passagesOf, select, useMarked, usePassage, type Passage } from '../state/passage';
import { sayDone } from '../state/points-done';
import { refresh, useResource } from '../state/resource';
import { IconButton, Notice } from '../ui/controls';
import { Icon, type IconName } from '../ui/icons';
import { useOnline } from '../ui/layout';
import { Sheet } from '../ui/sheet';
import { WritingSheet } from '../ui/writing';
import { failure } from './failure';
import { NewPoint } from './points-new';
import { useSaid } from './points-parts';
import { Undo, UNDO_MS } from './since';
import { appear } from '../state/appear';

const LOOK: Record<GestureKind, IconName> = {
  note: 'bookmark-plus',
  ask: 'message-circle-question-mark',
  review: 'list-plus',
  point: 'list-checks',
};

interface Writing {
  gesture: GestureView;
  passage: Passage;
  /** The version the passage was chosen in: a newer one may come while the words are written. */
  version: number;
}

/** What was typed is about one passage, for one gesture: it never shows up under another. */
const draftOf = ({ gesture, passage, version }: Writing) => JSON.stringify([gesture.kind, version, passage.quote]);

/** The one that waits for a word: a question. The others may go without. */
const needsWords = (kind: GestureKind) => kind === 'ask';

function Choose({ box, pick, close }: { box: HTMLElement; pick: (block: HTMLElement) => void; close: () => void }) {
  const { t } = useWords();
  const [blocks] = useState(() => passagesOf(box));
  return (
    <Sheet labelledBy="choose-passage" onClose={close}>
      <div className="writing-head">
        <h2 id="choose-passage">{t('document.choose')}</h2>
        <IconButton icon="x" label={t('common.close')} onClick={close} data-first />
      </div>
      <ul className="doc-blocks">
        {blocks.map((block, index) => (
          <li key={index}>
            <button type="button" onClick={() => pick(block)}>
              <span className="gl-two">{block.textContent}</span>
            </button>
          </li>
        ))}
      </ul>
    </Sheet>
  );
}

/** At the bottom of the screen of a document. */
export function Gestures({ task, name, version, gestures, box, choosing, chosen }: {
  task: string;
  name: string;
  /** The version on the screen: the passage is a piece of it. */
  version: number;
  gestures: GestureView[];
  box: RefObject<HTMLElement | null>;
  /** The reader asked for the list of the passages. */
  choosing: boolean;
  chosen: () => void;
}) {
  const words = useWords();
  const { t } = words;
  const online = useOnline();
  const { passage, clear } = usePassage(box, gestures.length > 0);
  const [writing, setWriting] = useState<Writing | null>(null);
  const [texts, setTexts] = useState<Readonly<Record<string, string>>>({});
  const typed = (about: Writing) => texts[draftOf(about)] ?? '';
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [done, setDone] = useState<ReactedView | { undone: string } | null>(null);
  /** The same key as long as the same thing is sent: a lost answer does not do it twice. */
  const key = useRef({ of: '', key: '' });
  const panel = useRef<HTMLDivElement>(null);
  const byList = useRef(false);
  useMarked(writing?.passage.range ?? null);
  // A point can also be kept for oneself: it has the form of the points, with its words.
  const pointing = writing?.gesture.kind === 'point';
  const offers = gestures.some((one) => one.kind === 'point');
  const points = useResource(`points:${task}`, () => (offers ? api.points(task) : Promise.resolve(null)));
  const note = points.data?.note ?? null;
  const said = useSaid(task);
  const close = () => {
    setWriting(null);
    setProblem(null);
  };

  useEffect(() => {
    if (!done) return;
    const timer = setTimeout(() => setDone(null), UNDO_MS);
    return () => clearTimeout(timer);
  }, [done]);
  useEffect(() => {
    if (passage && byList.current) panel.current?.querySelector('button')?.focus({ preventScroll: true });
    byList.current = false;
  }, [passage]);

  const send = async (about: Writing) => {
    const { gesture, passage, version } = about;
    const body = { kind: gesture.kind, version, quote: passage.quote, text: typed(about).trim() };
    const of = JSON.stringify(body);
    if (key.current.of !== of) key.current = { of, key: newKey() };
    setBusy(true);
    setProblem(null);
    try {
      setDone(await api.react(task, name, { key: key.current.key, ...body }));
      key.current = { of: '', key: '' };
      setWriting(null);
      setTexts(({ [draftOf(about)]: _sent, ...others }) => others);
      clear();
    } catch (error) {
      setProblem(failure(words, error as Error, true));
    } finally {
      setBusy(false);
      refresh();
    }
  };

  const undo = async ({ made, undone }: ReactedView) => {
    setDone(null);
    try {
      await api.undoReaction(task, made);
      setDone({ undone });
    } catch (error) {
      setProblem(failure(words, error as Error));
    } finally {
      refresh();
    }
  };

  const failed = problem && !writing;
  return (
    <>
      {done || failed || said ? (
        <div ref={appear} className="foot">
          {said}
          {failed ? (
            <Notice tone="danger" icon="triangle-alert">
              {problem}
            </Notice>
          ) : null}
          {done && 'made' in done ? (
            <Undo text={done.text} label={done.undo} undo={done.undo ? () => void undo(done) : null} />
          ) : done ? (
            <Undo text={done.undone} undo={null} />
          ) : null}
        </div>
      ) : passage && !writing ? (
        // A tap must not drop the selection before it is read.
        <div ref={panel} className="doc-gestures" role="group" aria-label={t('document.gestures')} onPointerDown={(event) => event.preventDefault()}>
          {gestures.map((gesture) => (
            <button
              key={gesture.kind}
              type="button"
              disabled={!online}
              onClick={() => {
                setProblem(null);
                setWriting({ gesture, passage, version });
              }}
            >
              <Icon name={LOOK[gesture.kind]} size={20} />
              <span>
                {gesture.label}
                <span className="gl-small">{gesture.detail}</span>
              </span>
            </button>
          ))}
        </div>
      ) : null}
      {writing && pointing && note ? (
        <NewPoint
          task={task}
          words={note}
          passage={{ document: name, version: writing.version, quote: writing.passage.quote }}
          shared={async (text, key) => {
            setDone(await api.react(task, name, { key, kind: 'point', version: writing.version, quote: writing.passage.quote, text }));
            close();
            clear();
          }}
          noted={(kept) => {
            sayDone(task, kept);
            close();
            clear();
          }}
          onClose={close}
        />
      ) : writing ? (
        <WritingSheet
          title={writing.gesture.title}
          about={writing.passage.quote}
          placeholder={writing.gesture.placeholder}
          send={writing.gesture.send}
          text={typed(writing)}
          edit={(text) => setTexts((others) => ({ ...others, [draftOf(writing)]: text }))}
          optional={!needsWords(writing.gesture.kind)}
          busy={busy}
          problem={problem}
          done={() => void send(writing)}
          onClose={close}
        />
      ) : null}
      {choosing && box.current ? (
        <Choose
          box={box.current}
          close={chosen}
          pick={(block) => {
            chosen();
            byList.current = true;
            block.scrollIntoView({ block: 'center' });
            // Once the sheet is gone: nothing behind it can be selected.
            setTimeout(() => select(block));
          }}
        />
      ) : null}
    </>
  );
}
