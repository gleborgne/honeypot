// Noting a point: for the task, or for the human alone.

import { useState } from 'react';
import { api } from '../api/client';
import type { NoteWordsView } from '../api/types/NoteWordsView';
import type { PointDoneView } from '../api/types/PointDoneView';
import type { PointPassage } from '../api/types/PointPassage';
import { blank } from '../state/draft';
import { useStore } from '../state/store';
import { Icon } from '../ui/icons';
import { PointPhotos } from '../ui/point-photos';
import { PointSheet, useSend } from './points-parts';

/** The choice of the last point, proposed again. */
let kept = false;

export function NewPoint({ task, words, passage = null, shared = null, noted, onClose }: {
  task: string;
  words: NoteWordsView;
  /** The passage of a document the point is about. */
  passage?: PointPassage | null;
  /** How a shared point is sent, when it is not by the route of the points; it says itself what it did. */
  shared?: ((text: string, key: string) => Promise<void>) | null;
  noted: (done: PointDoneView) => void;
  onClose: () => void;
}) {
  const [text, setText] = useState('');
  const [mine, setMine] = useState(kept);
  const [store] = useState(blank);
  const { images, pending } = useStore(store);
  const { busy, problem, send, forget } = useSend();
  const choose = (keep: boolean) => {
    kept = keep;
    setMine(keep);
    forget();
  };
  const note = () => {
    const point = { text: text.trim(), private: mine, passage, images: images.map((picture) => picture.body) };
    void send(
      point,
      async (key) => {
        // The other way takes words only.
        if (!mine && shared && point.images.length === 0) return shared(point.text, key);
        noted(await api.notePoint(task, { key, ...point }));
      },
      true,
    );
  };
  return (
    <PointSheet
      title={words.title}
      placeholder={words.placeholder}
      text={text}
      edit={setText}
      foot={mine ? words.foot_keep : words.foot_share}
      save={words.save}
      busy={busy}
      problem={problem}
      done={note}
      onClose={onClose}
      // A passage says by itself what a shared point is about.
      optional={images.length > 0 || (passage !== null && !mine)}
      waiting={pending > 0}
      photos={<PointPhotos store={store} words={words.pictures} kept={[]} drop={() => {}} add busy={busy} />}
    >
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
