// The box at the bottom of a task or a chat.

import type { MessageBody } from '../api/types/MessageBody';
import { useWords } from '../i18n/strings';
import { draft, edit, submit } from '../state/draft';
import { refresh } from '../state/resource';
import { useStore } from '../state/store';
import { useOnline } from '../ui/layout';
import { Icon } from '../ui/icons';
import { PickPictures, PictureList } from '../ui/pictures';
import { failure } from './failure';

export function Composer({ scope, label, images, send }: {
  scope: string;
  label: string;
  images: boolean;
  send: (body: MessageBody) => Promise<void>;
}) {
  const words = useWords();
  const { t } = words;
  const online = useOnline();
  const store = draft(scope);
  const current = useStore(store);
  const { text, sending, error } = current;
  const empty = text.trim() === '' && current.images.length === 0;

  const go = async () => {
    if (empty || !online) return;
    const sent = await submit(
      store,
      (key, message, pictures) => send({ key, text: message, images: pictures }),
      (cause) => failure(words, cause),
    );
    if (sent) refresh();
  };

  return (
    <form
      className="composer"
      onSubmit={(event) => {
        event.preventDefault();
        void go();
      }}
    >
      {error ? (
        <div className="send-failed" role="alert">
          <Icon name="triangle-alert" size={18} />
          <span>{error}</span>
          <button type="submit" className="link-btn" disabled={!online}>
            {t('common.retry')}
          </button>
        </div>
      ) : null}
      <PictureList pictures={current.images} remove={(index) => edit(store, { images: current.images.filter((_, i) => i !== index) })} />
      <div className="composer-row">
        {images ? (
          <PickPictures
            label={t('write.attach')}
            className="icon-btn"
            have={current.images.length}
            add={(more) => edit(store, { images: [...store.get().images, ...more] })}
          />
        ) : null}
        <textarea
          rows={1}
          aria-label={label}
          placeholder={`${label}…`}
          value={text}
          readOnly={sending}
          onChange={(event) => edit(store, { text: event.target.value })}
        />
        <button type="submit" className="send" aria-label={t('write.send')} disabled={empty || sending || !online}>
          <Icon name={sending ? 'loader-circle' : 'arrow-up'} size={22} />
        </button>
      </div>
    </form>
  );
}
