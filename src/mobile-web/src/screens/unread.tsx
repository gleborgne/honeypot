// A message its agent has not read yet: it is changed, taken back, or given at once.

import { api } from '../api/client';
import type { ThreadBlock } from '../api/types/ThreadBlock';
import type { UnreadView } from '../api/types/UnreadView';
import { useWords } from '../i18n/strings';
import type { Talk } from '../state/talk';
import { Button } from '../ui/controls';
import { Icon } from '../ui/icons';
import { WordsSheet } from '../ui/words-sheet';
import { useDoing } from './doing';
import type { ReactNode } from 'react';

export interface Editing {
  talk: Talk;
  message: string;
  text: string;
}

export function UnreadCard({ block, unread, talk, edit, children }: {
  block: Extract<ThreadBlock, { type: 'mine' }>;
  unread: UnreadView;
  talk: Talk;
  edit: (editing: Editing) => void;
  /** Its pictures. */
  children: ReactNode;
}) {
  const { t } = useWords();
  const { run, disabled } = useDoing();
  const { message, text } = unread;
  return (
    <section className="card unread" aria-label={t('unread.title')}>
      <span className="gl-small">{t('unread.title')}</span>
      <p className="plain">{block.text}</p>
      {children}
      <div className="buttons">
        {text.trim() === '' ? null : (
          <Button disabled={disabled} onClick={() => edit({ talk, message, text })}>
            <Icon name="pencil" size={16} /> {t('unread.edit')}
          </Button>
        )}
        <Button disabled={disabled} onClick={() => void run(() => api.removeMessage(talk, message), t('unread.removed'))}>
          <Icon name="x" size={16} /> {t('unread.remove')}
        </Button>
      </div>
      {unread.can_send_now ? (
        <>
          <Button tone="primary" disabled={disabled} onClick={() => void run(() => api.sendNow(talk, message))}>
            {t('unread.now')}
          </Button>
          <p className="gl-small">{t('unread.now_hint')}</p>
        </>
      ) : null}
    </section>
  );
}

/** Held by the conversation: once the agent read the message, the card goes and the text stays. */
export function EditUnread({ editing: { talk, message, text }, onClose }: { editing: Editing; onClose: () => void }) {
  const { t } = useWords();
  const { run, disabled } = useDoing();
  return (
    <WordsSheet
      title={t('unread.edit_title')}
      label={t('message.mine')}
      first={text}
      long
      disabled={disabled}
      save={async (next) => (await run(() => api.editMessage(talk, message, next), t('unread.edited'))) !== null}
      onClose={onClose}
    />
  );
}
