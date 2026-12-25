// The photos of a note on a point: those it had, those just taken, each with its "Remove", and the
// button that adds one.

import type { PictureWordsView } from '../api/types/PictureWordsView';
import type { PointPictureView } from '../api/types/PointPictureView';
import type { Draft } from '../state/draft';
import { useStore, type Store } from '../state/store';
import { useWords } from '../i18n/strings';
import { MAX_PICTURES, PickPictures, Thumbnail } from './pictures';
import { PrivateImage } from './private-image';

/** The pictures of a part of a point, each opening large. */
export function Shots({ list }: { list: PointPictureView[] }) {
  if (list.length === 0) return null;
  return (
    <div className="pt-shots">
      {list.map((picture) => (
        <PrivateImage key={picture.file} url={picture.url} name={picture.label} />
      ))}
    </div>
  );
}

export function PointPhotos({ store, words, kept, drop, add, busy }: {
  store: Store<Draft>;
  words: PictureWordsView;
  /** Those the note already has. */
  kept: PointPictureView[];
  drop: (file: string) => void;
  /** Whether new ones can be taken: a change of the text only removes. */
  add: boolean;
  busy: boolean;
}) {
  const { t } = useWords();
  const { images, pending, pictureError } = useStore(store);
  const count = kept.length + images.length;
  const discard = (index: number) => store.set({ ...store.get(), images: store.get().images.filter((_, i) => i !== index), key: null, pictureError: null });
  const remove = (name: string, act: () => void) => (
    <button type="button" className="link-btn pt-remove" disabled={busy} aria-label={`${words.remove} ${name}`} onClick={act}>
      {words.remove}
    </button>
  );
  const label = count + pending === 0 ? words.photo : words.other;
  return (
    <>
      {pending > 0 ? (
        <p className="note" role="status">
          {t('write.preparing')}
        </p>
      ) : null}
      {pictureError ? (
        <p className="note alert" role="alert">
          {pictureError}
        </p>
      ) : null}
      <div className={count === 1 ? 'pt-photos pt-one' : 'pt-photos'}>
        {count === 0 ? null : (
          <ul>
            {kept.map((picture) => (
              <li key={picture.file}>
                <PrivateImage url={picture.url} name={picture.label} />
                {remove(picture.label, () => drop(picture.file))}
              </li>
            ))}
            {images.map((picture, index) => (
              <li key={`${picture.body.name}-${index}`}>
                <Thumbnail blob={picture.blob} />
                {remove(picture.body.name, () => discard(index))}
              </li>
            ))}
          </ul>
        )}
        {add && count + pending < MAX_PICTURES ? (
          <PickPictures store={store} used={kept.length} label={label} className="btn btn-secondary pt-pick">
            {label}
          </PickPictures>
        ) : null}
      </div>
    </>
  );
}
