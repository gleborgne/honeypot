// What a message of a task offers: a point about it, an answer to its author, its text.

import { useEffect, useRef, useState, type PointerEvent, type SyntheticEvent } from 'react';
import type { AgentPlace } from '../api/types/AgentPlace';
import type { ThreadBlock } from '../api/types/ThreadBlock';
import { useWords } from '../i18n/strings';
import { copyText } from '../state/copy';
import { agentHref, go } from '../state/router';
import { tell } from '../state/told';
import { IconButton } from '../ui/controls';
import { MenuSheet } from '../ui/menu';
import { AddPoint } from './add-point';

export type Message = Extract<ThreadBlock, { type: 'mine' | 'theirs' }>;

export const PRESS_MS = 500;
/** A finger that goes further scrolls. */
const STILL = 10;

/** A finger that stays on a message opens its menu. The mouse keeps its own selection. */
export function useLongPress(open: (() => void) | null) {
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const start = useRef({ x: 0, y: 0 });
  const stop = () => {
    clearTimeout(timer.current);
    timer.current = undefined;
  };
  useEffect(() => stop, []);
  if (!open) return {};
  return {
    onPointerDown: (event: PointerEvent) => {
      stop();
      // A link and a picture do their own thing.
      if (event.pointerType !== 'touch' || (event.target as Element).closest('a, button, img')) return;
      start.current = { x: event.clientX, y: event.clientY };
      timer.current = setTimeout(() => {
        timer.current = undefined;
        open();
      }, PRESS_MS);
    },
    onPointerMove: (event: PointerEvent) => {
      if (Math.hypot(event.clientX - start.current.x, event.clientY - start.current.y) > STILL) stop();
    },
    onPointerUp: stop,
    onPointerCancel: stop,
    // Android asks for its own menu at about the same time.
    onContextMenu: (event: SyntheticEvent) => {
      if (timer.current !== undefined) event.preventDefault();
    },
  };
}

export function More({ open }: { open: () => void }) {
  const { t } = useWords();
  return (
    <span className="msg-more">
      <IconButton icon="ellipsis-vertical" label={t('message.actions')} aria-haspopup="dialog" onClick={open} />
    </span>
  );
}

export function MessageMenu({ message, task, here, write, onClose }: {
  message: Message;
  task: string;
  here: AgentPlace | null;
  /** Goes to the box at the bottom; `null`: there is none. */
  write: (() => void) | null;
  onClose: () => void;
}) {
  const { t } = useWords();
  const [noting, setNoting] = useState(false);
  const author = message.type === 'mine' ? t('message.me') : message.author;
  if (noting) return <AddPoint first={task} fixed about={{ author, text: message.text }} onClose={onClose} />;

  const agent = message.type === 'theirs' ? message.agent : null;
  const other = agent !== null && !(here?.execution === agent.execution && here.agent === agent.agent);
  const answer = () => {
    onClose();
    if (other) go(agentHref(task, agent));
    // Once the sheet gave the focus back.
    else setTimeout(() => write?.());
  };
  const copy = async () => {
    const copied = await copyText(message.text);
    onClose();
    tell({ text: t(copied ? 'message.copied' : 'message.not_copied'), failed: !copied });
  };
  return (
    <MenuSheet
      title={message.type === 'mine' ? t('message.mine') : t('message.of', { name: message.author })}
      detail={`${message.stamp} · ${message.text}`}
      groups={[
        [
          { icon: 'sticky-note-plus', label: t('message.note'), act: () => setNoting(true) },
          message.type === 'theirs' && (other || write !== null) && { icon: 'message-circle', label: t('message.write', { name: message.author }), act: answer },
          { icon: 'copy', label: t('message.copy'), act: () => void copy() },
        ],
      ]}
      onClose={onClose}
    />
  );
}
