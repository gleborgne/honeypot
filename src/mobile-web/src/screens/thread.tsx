// The messages of a task or of a chat.

import { memo, useEffect, useLayoutEffect, useRef, useState, type ReactNode, type Ref } from 'react';
import type { AgentPlace } from '../api/types/AgentPlace';
import type { Choice } from '../api/types/Choice';
import type { ImageLink } from '../api/types/ImageLink';
import type { ThreadBlock } from '../api/types/ThreadBlock';
import type { ThreadView } from '../api/types/ThreadView';
import { useWords } from '../i18n/strings';
import { draft, type Draft } from '../state/draft';
import { agentHref, href } from '../state/router';
import { useStore } from '../state/store';
import type { Talk } from '../state/talk';
import { Button, Disc } from '../ui/controls';
import { Icon } from '../ui/icons';
import { useOnline } from '../ui/layout';
import { Markdown } from '../ui/markdown';
import { Tile } from '../ui/lines';
import { PrivateImage } from '../ui/private-image';
import { MessageMenu, More, useLongPress, type Message } from './message-menu';
import { Proposal } from './proposal';
import { EditUnread, UnreadCard, type Editing } from './unread';
import { OrderBlock, WorkBlock } from './work';

/** Answers a request inside a chat; a task sends to the screen of the request instead. */
export type AnswerHere = (block: Extract<ThreadBlock, { type: 'ask' }>, choice: Choice) => void;

function Images({ images }: { images: ImageLink[] }) {
  if (images.length === 0) return null;
  return (
    <div className="bubble-images">
      {images.map((image) => (
        <PrivateImage key={image.url} url={image.url} name={image.name} />
      ))}
    </div>
  );
}

/** Who speaks; the name opens the work of the agent, unless it is already on screen. */
function Speaker({ block, task, here, more }: { block: Extract<ThreadBlock, { type: 'theirs' }>; task: string | null; here: AgentPlace | null; more: ReactNode }) {
  const { t } = useWords();
  const { agent } = block;
  const door = task && agent && !(here && here.execution === agent.execution && here.agent === agent.agent) ? agentHref(task, agent) : null;
  return (
    <span className="speaker">
      {door ? (
        <a href={door} title={t('task.see_agent')}>
          {block.author}
          <Icon name="chevron-right" size={16} />
        </a>
      ) : (
        <strong>{block.author}</strong>
      )}
      <span className="stamp">{block.stamp}</span>
      {more}
    </span>
  );
}

function Block({ block, task, here, talk, last, answer, busy, onMenu, onEdit }: {
  block: ThreadBlock;
  /** Whose conversation it is; `null`: that of a whole task. */
  talk: Talk | null;
  onEdit: (editing: Editing) => void;
  task: string | null;
  here: AgentPlace | null;
  last: boolean;
  answer?: AnswerHere | undefined;
  busy: boolean;
  /** Opens the menu of a message; `null`: it has none. */
  onMenu: ((block: Message) => void) | null;
}) {
  const { t } = useWords();
  const online = useOnline();
  const message = block.type === 'mine' || block.type === 'theirs' ? block : null;
  const menu = onMenu && message && message.text.trim() !== '' ? () => onMenu(message) : null;
  const press = useLongPress(menu);
  const more = menu ? <More open={menu} /> : null;
  const pressed = menu ? ' msg-pressed' : '';
  switch (block.type) {
    case 'event':
      return <p className={`event event-line${block.alert ? ' alert' : ''}`}><span>{block.text}</span></p>;
    case 'mine': {
      const agent = block.unread?.agent;
      const to = agent && task !== null ? { task, place: agent } : talk;
      if (block.unread && to) {
        return (
          <UnreadCard block={block} unread={block.unread} talk={to} edit={onEdit}>
            <Images images={block.images} />
          </UnreadCard>
        );
      }
      return (
        <div className={`msg mine${pressed}`}>
          <span className="msg-more">
            <span className="stamp">{block.waiting ? `${block.stamp} · ${t('thread.unread')}` : block.stamp}</span>
            {more}
          </span>
          <div className="bubble" {...press}>
            <p className="plain">{block.text}</p>
            <Images images={block.images} />
          </div>
        </div>
      );
    }
    case 'proposal':
      return <Proposal block={block} />;
    case 'theirs':
      return (
        <div className={`msg theirs${pressed}`}>
          <div className="said-by">
            <Tile icon="bot" tone="run" small />
            <Speaker block={block} task={task} here={here} more={more} />
          </div>
          <div className="bubble" {...press}>
            <Markdown text={block.text} />
            <Images images={block.images} />
          </div>
        </div>
      );
    case 'order':
      return <OrderBlock block={block} task={task} />;
    case 'work':
      return <WorkBlock block={block} last={last} />;
    case 'document':
      return task === null ? (
        <p className="event">{block.title}</p>
      ) : (
        <a className="row-card doc-chip" href={href('tasks', task, 'documents', block.name)}>
          <Icon name="file-text" />
          <span>{block.title}</span>
          <Icon name="chevron-right" size={18} />
        </a>
      );
    case 'ask': {
      const head = (
        <>
          <Disc icon="hand" tone="accent" />
          <span className="grow">{block.text}</span>
        </>
      );
      if (!answer) {
        return (
          <a className="card waiting ask" href={href('requests', block.request)}>
            <span className="ask-head">
              {head}
              <Icon name="chevron-right" />
            </span>
            {block.command ? <code className="command">{block.command}</code> : null}
          </a>
        );
      }
      return (
        <div className="card waiting ask">
          <span className="ask-head">{head}</span>
          {block.command ? <code className="command">{block.command}</code> : null}
          {block.choices.map((choice) =>
            choice.blocked ? (
              <p key={choice.kind} className="note alert">
                {choice.blocked}
              </p>
            ) : null,
          )}
          <div className="buttons">
            {block.choices.map((choice) => (
              <Button key={choice.kind} tone={choice.primary ? 'primary' : 'secondary'} disabled={!online || busy || !!choice.blocked} onClick={() => answer(block, choice)}>
                {choice.label}
              </Button>
            ))}
          </div>
        </div>
      );
    }
    case 'answered':
      return (
        <div className="answered">
          <span>{block.question}</span>
          <span>
            <Icon name="check" size={16} /> {block.answer}
          </span>
          <span className="stamp">
            {block.by} · {block.stamp}
          </span>
        </div>
      );
  }
}

const Shown = memo(Block, (a, b) =>
  a.task === b.task && a.here?.execution === b.here?.execution && a.here?.agent === b.here?.agent &&
  JSON.stringify(a.talk) === JSON.stringify(b.talk) && a.last === b.last && a.answer === b.answer && a.busy === b.busy &&
  (a.block === b.block || JSON.stringify(a.block) === JSON.stringify(b.block)),
);

/** Keeps the latest message in view, unless the reader went up to read older ones. */
function useFollow(marker: string, first: string | undefined, sending: boolean, older: (() => void) | null) {
  const end = useRef<HTMLDivElement>(null);
  const following = useRef(true);
  /** The first message, whose place on screen stays when older ones come above it. */
  const anchor = useRef<{ node: Element; top: number; first: string | undefined } | null>(null);
  const head = useRef<HTMLElement>(null);
  const load = useRef(() => {});
  load.current = () => {
    const node = head.current?.nextElementSibling;
    if (!older || !node) return;
    anchor.current = { node, top: node.getBoundingClientRect().top, first };
    older();
  };
  useEffect(() => {
    const box = end.current?.closest<HTMLElement>('[data-scroll]');
    if (!box) return;
    // Its place is not kept from one visit to the next: it goes to its end.
    box.dataset['follows'] = '';
    // The browser would move the page too when messages come above.
    box.style.setProperty('overflow-anchor', 'none');
    let before = box.scrollTop;
    const watch = () => {
      following.current = box.scrollHeight - box.scrollTop - box.clientHeight < 80;
      const up = box.scrollTop < before;
      before = box.scrollTop;
      // The reader goes on while the older ones are on their way.
      if (anchor.current) anchor.current.top = anchor.current.node.getBoundingClientRect().top;
      else if (up && box.scrollTop < box.clientHeight) load.current();
    };
    box.addEventListener('scroll', watch, { passive: true });
    // The header may grow, or a picture arrive, after the messages are drawn.
    const resized =
      typeof ResizeObserver === 'undefined'
        ? null
        : new ResizeObserver(() => {
            if (following.current) box.scrollTop = box.scrollHeight;
          });
    resized?.observe(box);
    if (end.current?.parentElement) resized?.observe(end.current.parentElement);
    return () => {
      delete box.dataset['follows'];
      box.style.removeProperty('overflow-anchor');
      box.removeEventListener('scroll', watch);
      resized?.disconnect();
    };
  }, []);
  useLayoutEffect(() => {
    const box = end.current?.closest<HTMLElement>('[data-scroll]');
    // Who sends a message wants to see it, wherever they were reading.
    if (sending) following.current = true;
    // Something else was said: the older ones are still on their way.
    const came = anchor.current && anchor.current.first !== first ? anchor.current : null;
    if (came) anchor.current = null;
    if (box && came && !sending && !following.current) {
      if (came.node.isConnected) box.scrollTop += came.node.getBoundingClientRect().top - came.top;
    } else if (box && following.current) box.scrollTop = box.scrollHeight;
    // Too few to scroll: nobody could go up to ask for the others.
    if (box && !anchor.current && box.clientHeight > 0 && box.scrollHeight <= box.clientHeight) load.current();
  }, [marker, first, sending]);
  /** They did not come: the reader asks again. */
  function retry() {
    anchor.current = null;
    load.current();
  }
  return { end, head, retry };
}

/** A message that was taken and that the PC does not show yet, in milliseconds. */
const SOON = 3000;

/** The message on its way: from the tap until the PC shows it, never twice and never nowhere. */
function useLeaving({ sending, text, error }: Draft, blocks: ThreadBlock[]): string | null {
  const [gone, setGone] = useState<{ text: string; before: number } | null>(null);
  const said = (text: string) => blocks.filter((block) => block.type === 'mine' && block.text.trim() === text).length;
  const words = text.trim();
  if (sending && gone?.text !== words) setGone({ text: words, before: said(words) });
  const over = gone !== null && !sending && (error !== null || said(gone.text) > gone.before);
  if (over) setGone(null);
  useEffect(() => {
    if (sending || gone === null) return;
    const timer = setTimeout(() => setGone(null), SOON);
    return () => clearTimeout(timer);
  }, [sending, gone]);
  return gone !== null && !over && said(gone.text) <= gone.before ? gone.text : null;
}

export function Thread({ thread, older, olderFailed = false, scope, task, chat = null, here = null, write = null, answer, answering = false, children }: {
  thread: ThreadView;
  /** Brings the messages before these ones, when the reader comes near the first. */
  older?: (() => void) | undefined;
  olderFailed?: boolean;
  /** The draft of this conversation. */
  scope: string;
  task: string | null;
  /** The chat this is. */
  chat?: string | null;
  /** The agent whose page this is. */
  here?: AgentPlace | null;
  /** Goes to the box at the bottom. */
  write?: (() => void) | null;
  answer?: AnswerHere;
  answering?: boolean;
  children?: ReactNode;
}) {
  const { t } = useWords();
  const current = useStore(draft(scope));
  const [menu, setMenu] = useState<Message | null>(null);
  const [editing, setEditing] = useState<Editing | null>(null);
  const talk = chat !== null ? { chat } : task !== null && here ? { task, place: here } : null;
  const leaving = useLeaving(current, thread.blocks);
  const last = thread.blocks.at(-1);
  const { end, head, retry } = useFollow(
    `${thread.cut}:${thread.blocks.length}:${last?.id}:${thread.busy}`,
    thread.blocks[0]?.id,
    current.sending,
    thread.cut && older ? older : null,
  );
  return (
    <div className="thread">
      {thread.cut && (older ? (
        olderFailed ? (
          <button ref={head as Ref<HTMLButtonElement>} type="button" className="btn btn-secondary" onClick={retry}>{t('thread.load_older')}</button>
        ) : (
          <p ref={head as Ref<HTMLParagraphElement>} className="event busy">
            <Icon name="loader-circle" size={14} /> {t('thread.older_coming')}
          </p>
        )
      ) : <p className="event">{t('thread.older')}</p>)}
      {thread.blocks.length === 0 && leaving === null ? <p className="event">{t('thread.empty')}</p> : null}
      {thread.blocks.map((block) => (
        <Shown key={block.id} block={block} task={task} here={here} talk={talk} onEdit={setEditing} last={block === last} answer={answer} busy={answering} onMenu={task === null ? null : setMenu} />
      ))}
      {leaving !== null ? (
        <div className="msg mine" role="status">
          <span className="stamp">{t('write.sending')}</span>
          <div className="bubble">
            <p className="plain">{leaving}</p>
          </div>
        </div>
      ) : null}
      {thread.busy ? (
        <p className="event busy" role="status">
          <Icon name="loader-circle" size={14} /> {t('thread.busy')}
        </p>
      ) : null}
      {children}
      {menu && task !== null ? <MessageMenu key={menu.id} message={menu} task={task} here={here} write={write} onClose={() => setMenu(null)} /> : null}
      {editing ? <EditUnread editing={editing} onClose={() => setEditing(null)} /> : null}
      <div ref={end} />
    </div>
  );
}
