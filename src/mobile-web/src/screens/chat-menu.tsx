// What is done with a whole chat: its model, another one like it with nothing said, its end.

import { useState } from 'react';
import { api } from '../api/client';
import type { ChatRow } from '../api/types/ChatRow';
import type { SessionView } from '../api/types/SessionView';
import { useWords } from '../i18n/strings';
import { go, href } from '../state/router';
import { tell } from '../state/told';
import { useOnline } from '../ui/layout';
import { MenuSheet } from '../ui/menu';
import { useConfirm } from '../ui/sheet';
import { useDoing } from './doing';
import { EngineSheet } from './engine';

export function ChatMenu({ chat, session = null, gone, onClose }: {
  chat: ChatRow;
  /** Known on the page of the chat only. */
  session?: SessionView | null;
  /** The chat is deleted. */
  gone: () => void;
  onClose: () => void;
}) {
  const { t } = useWords();
  const online = useOnline();
  const { run, disabled } = useDoing();
  const { sheet, ask } = useConfirm(!online);
  const [step, setStep] = useState<'menu' | 'engine' | 'delete'>('menu');
  const afresh = async () => {
    onClose();
    const made = await run(() => api.chatAfresh(chat.id));
    if (!made) return;
    const { id, warning } = made.value;
    if (warning) tell({ text: warning, failed: true });
    go(href('chats', id));
  };
  const remove = async () => {
    setStep('delete');
    const yes = await ask({
      title: t('chats.delete_title'),
      text: t('chats.delete_text'),
      command: chat.title,
      safe: t('chats.delete_keep'),
      button: t('chats.delete_button'),
    });
    if (yes && (await run(() => api.deleteChat(chat.id), t('chats.deleted')))) gone();
    onClose();
  };
  if (step === 'engine') return <EngineSheet talk={{ chat: chat.id }} about={chat.title} onClose={onClose} />;
  if (step === 'delete') return sheet;
  return (
    <MenuSheet
      title={chat.title}
      detail={[chat.project, chat.agent].filter(Boolean).join(' · ')}
      groups={[
        [
          (session === null || session.can_change_model || session.can_change_effort) && {
            icon: 'sliders-horizontal',
            label: t('chats.engine'),
            hint: session ? [session.model, session.effort].filter(Boolean).join(' · ') : null,
            more: true,
            act: () => setStep('engine'),
          },
          { icon: 'rotate-ccw', label: t('chats.afresh'), hint: t('chats.afresh_hint'), disabled, act: () => void afresh() },
        ],
        [{ icon: 'trash-2', label: t('chats.delete'), danger: true, disabled, act: () => void remove() }],
      ]}
      onClose={onClose}
    />
  );
}
