// Noting a point: for the task, or for the human alone.

import { useRef, useState, type ReactNode } from 'react';
import { api } from '../api/client';
import { newKey } from '../api/key';
import type { NoteWordsView } from '../api/types/NoteWordsView';
import type { PointDoneView } from '../api/types/PointDoneView';
import type { PointPassage } from '../api/types/PointPassage';
import { blank, edit, type Draft } from '../state/draft';
import { useStore, type Store } from '../state/store';
import { Icon } from '../ui/icons';
import { PointPhotos } from '../ui/point-photos';
import { PointSheet, useSend } from './points-parts';

/** The choice of the last point, proposed again. */
let kept = false;

/** The message a point is about: quoted under its words. */
export interface About {
  author: string;
  text: string;
}
const QUOTED = 600;

function quoted({ author, text }: About): string {
  const kept = text.length > QUOTED ? `${text.slice(0, QUOTED)}…` : text;
  return [`> ${author}`, '>', ...kept.split('\n').map((line) => `> ${line}`)].join('\n');
}

export function NewPoint({ task, words, passage = null, about = null, shared = null, keepIn = null, top, noted, onClose }: {
  task: string;
  words: NoteWordsView;
  /** The passage of a document the point is about. */
  passage?: PointPassage | null;
  about?: About | null;
  /** Where the words and the photos stay when the sheet gives way to another. */
  keepIn?: Store<Draft> | null;
  /** Over the words. */
  top?: ReactNode;
  /** How a shared point is sent, when it is not by the route of the points; it says itself what it did. */
  shared?: ((text: string, key: string) => Promise<void>) | null;
  noted: (done: PointDoneView) => void;
  onClose: () => void;
}) {
  const [mine, setMine] = useState(kept);
  const [own] = useState(blank);
  const store = keepIn ?? own;
  const { images, pending, text } = useStore(store);
  const sendKeys = useRef(new Map<string, string>());
  const { busy, problem, send, forget } = useSend();
  const choose = (keep: boolean) => {
    kept = keep;
    setMine(keep);
    forget();
  };
  /** `now`: it leaves as soon as it is noted. */
  const note = (now: boolean) => {
    const said = text.trim();
    const point = { text: about ? `${said}\n\n${quoted(about)}` : said, private: mine, passage, images: images.map((picture) => picture.body) };
    void send(
      point,
      async (key) => {
        // The other way takes words only.
        if (!mine && shared && point.images.length === 0) return shared(point.text, key);
        const done = await api.notePoint(task, { key, ...point });
        const way = words.send?.way;
        // Nobody works any more: it is noted, and waits in the list.
        if (!now || !way || done.select === undefined) return noted(done);
        // Tried again with the same keys, the PC notes it once and sends it once.
        const own = sendKeys.current.get(key) ?? newKey();
        sendKeys.current.set(key, own);
        noted(await api.sendPoints(task, { key: own, ids: [done.select], way }));
      },
      true,
    );
  };
  return (
    <PointSheet
      title={words.title}
      placeholder={words.placeholder}
      text={text}
      edit={(next) => edit(store, { text: next })}
      top={top}
      also={words.send && !mine && !shared ? { label: words.send.label, act: () => note(true) } : null}
      foot={mine ? words.foot_keep : words.foot_share}
      save={words.save}
      busy={busy}
      problem={problem}
      done={() => note(false)}
      onClose={onClose}
      // A passage says by itself what a shared point is about.
      optional={images.length > 0 || (passage !== null && !mine)}
      waiting={pending > 0}
      photos={<PointPhotos store={store} words={words.pictures} kept={[]} drop={() => {}} add busy={busy} />}
    >
      {about ? <blockquote className="writing-about">{about.text}</blockquote> : null}
      {passage ? <blockquote className="writing-about">{passage.quote}</blockquote> : null}
      <div className="seg" role="group">
        <button type="button" aria-pressed={!mine} onClick={() => choose(false)}>
          {words.share}
        </button>
        <button type="button" aria-pressed={mine} onClick={() => choose(true)}>
          <Icon name="lock" size={14} />
          {words.keep}
        </button>
      </div>
    </PointSheet>
  );
}
