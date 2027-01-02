// The box at the bottom of a task or a chat.

import type { RefObject } from 'react';
import type { MessageBody } from '../api/types/MessageBody';
import { useWords } from '../i18n/strings';
import { draft, edit, submit } from '../state/draft';
import { refresh } from '../state/resource';
import { useStore } from '../state/store';
import { useOnline } from '../ui/layout';
import { Icon } from '../ui/icons';
import { PickPictures, PictureList } from '../ui/pictures';
import { failure } from './failure';
import { appear } from '../state/appear';

export function Composer({ scope, label, images, send, field, sent }: {
  scope: string;
  label: string;
  images: boolean;
  send: (body: MessageBody) => Promise<void>;
  field?: RefObject<HTMLTextAreaElement | null>;
  sent?: () => void;
}) {
  const words = useWords();
  const { t } = words;
  const online = useOnline();
  const store = draft(scope);
  const current = useStore(store);
  const { text, sending, error } = current;
  const empty = text.trim() === '' && current.images.length === 0;
  const preparing = current.pending > 0;

  const go = async () => {
    if (empty || preparing || !online) return;
    const done = await submit(
      store,
      (key, message, pictures) => send({ key, text: message, images: pictures }),
      (cause) => failure(words, cause, true),
      undefined,
      true,
    );
    // What failed may have arrived, in whole or in part: the conversation says.
    refresh();
    if (done) sent?.();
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
        <div ref={appear} className="send-failed" role="alert">
          <Icon name="triangle-alert" size={18} />
          <span>{error}</span>
          <button type="submit" className="link-btn" disabled={!online || preparing}>
            {t('common.retry')}
          </button>
        </div>
      ) : null}
      <PictureList store={store} />
      <div className="composer-row">
        {images ? (
          <PickPictures store={store} label={t('write.attach')} className="icon-btn" />
        ) : null}
        <textarea
          ref={field}
          rows={1}
          aria-label={label}
          placeholder={sending ? t('write.sending') : `${label}…`}
          // It is in the conversation already. It comes back here when it does not go.
          value={sending ? '' : text}
          readOnly={sending}
          onChange={(event) => edit(store, { text: event.target.value })}
        />
        <button type="submit" className="send" aria-label={t('write.send')} disabled={empty || sending || preparing || !online}>
          <Icon name={sending ? 'loader-circle' : 'arrow-up'} size={22} />
        </button>
      </div>
    </form>
  );
}
