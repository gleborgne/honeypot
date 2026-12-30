// The chats: the list, one chat, and a new one.

import { useEffect, useRef, useState } from 'react';
import { answer } from '../api/answer';
import { api } from '../api/client';
import { ApiError } from '../api/http';
import type { ChatRow } from '../api/types/ChatRow';
import type { Choice } from '../api/types/Choice';
import { useWords } from '../i18n/strings';
import { aim, draft, edit, keep, submit } from '../state/draft';
import { lastChoice, lastOr, rememberProject } from '../state/last-choice';
import { refresh, useResource } from '../state/resource';
import { go, href } from '../state/router';
import { useStore } from '../state/store';
import { confirmSpec } from '../ui/confirm-answer';
import { Button, Empty, IconButton, IconLink, Notice } from '../ui/controls';
import { Icon } from '../ui/icons';
import { Foot, Loaded, Screen, Title, useOnline } from '../ui/layout';
import { Nav } from './nav';
import { PickPictures, PictureList } from '../ui/pictures';
import { useConfirm } from '../ui/sheet';
import { ChatMenu } from './chat-menu';
import { Composer } from './composer';
import { CreditCard } from './credit';
import { failure } from './failure';
import { Thread, type AnswerHere } from './thread';

function Row({ chat, onMenu }: { chat: ChatRow; onMenu: () => void }) {
  const { t } = useWords();
  const online = useOnline();
  return (
    <li>
      <a href={href('chats', chat.id)}>
        <span className="stack grow">
          <strong>{chat.title}</strong>
          {chat.waiting ? <span className="alert">{t('chats.waiting')}</span> : null}
          <span className="chips">
            <code className="chip">{chat.project}</code>
            <span className="meta">{chat.agent}</span>
          </span>
        </span>
        <span className={`when${chat.busy ? ' busy' : ''}`}>
          {chat.busy ? (
            <>
              <Icon name="loader-circle" size={14} />
              {t('chats.replying')}
            </>
          ) : (
            chat.when
          )}
        </span>
      </a>
      <IconButton icon="ellipsis-vertical" label={t('chats.actions_of', { title: chat.title })} aria-haspopup="dialog" disabled={!online} onClick={onMenu} />
    </li>
  );
}

export function Chats() {
  const { t } = useWords();
  const chats = useResource('chats', api.chats);
  const board = useResource('board', api.board);
  const [menu, setMenu] = useState<ChatRow | null>(null);
  return (
    <Screen
      header={
        <header className="home-head">
          <Title>{t('chats.title')}</Title>
          <IconLink icon="plus" label={t('chats.new')} to="#/chats/new" />
        </header>
      }
      foot={
        <Nav
          on="chats"
          waiting={{
            tasks: (board.data?.turns.length ?? 0) > 0,
            chats: chats.data?.some((chat) => chat.waiting) ?? false,
          }}
        />
      }
    >
      <Loaded resource={chats}>
        {(rows) =>
          rows.length === 0 ? (
            <Empty title={t('chats.empty_title')} text={t('chats.empty_text')} />
          ) : (
            <ul className="card chat-list">
              {rows.map((chat) => (
                <Row key={chat.id} chat={chat} onMenu={() => setMenu(chat)} />
              ))}
            </ul>
          )
        }
      </Loaded>
      {menu ? <ChatMenu key={menu.id} chat={menu} gone={() => undefined} onClose={() => setMenu(null)} /> : null}
    </Screen>
  );
}

export function Chat({ id }: { id: string }) {
  const words = useWords();
  const { t } = words;
  const online = useOnline();
  const last = useRef<Awaited<ReturnType<typeof api.chat>> | null>(null);
  const older = useRef(false);
  const chat = useResource(`chat:${id}`, async () => {
    const previous = last.current;
    const more = older.current;
    older.current = false;
    const page = await api.chat(id, previous?.cursor, more);
    if (previous && page.reuse !== undefined) {
      const blocks = page.thread.blocks;
      page.thread.blocks = blocks.slice(0, page.reuse).concat(previous.thread.blocks, blocks.slice(page.reuse));
    }
    last.current = page;
    return page;
  });
  const { sheet, ask, dismiss } = useConfirm(!online || !chat.fresh);
  const [answering, setAnswering] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [stopping, setStopping] = useState(false);
  const [menu, setMenu] = useState(false);
  const data = chat.data;
  // The answer the open sheet is about: answered, withdrawn or refused since, the sheet closes.
  const asking = useRef<{ request: string; kind: Choice['kind'] } | null>(null);
  useEffect(() => {
    const about = asking.current;
    if (!about || !chat.fresh || !data) return;
    const offered = data.thread.blocks.some(
      (block) => block.type === 'ask' && block.request === about.request && block.choices.some((choice) => choice.kind === about.kind && !choice.blocked),
    );
    if (!offered) dismiss();
  });

  const answerHere: AnswerHere = (block, choice) => {
    setAnswering(true);
    setProblem(null);
    answer({
      choice,
      send: (body) => api.chatAnswer(id, block.request, body),
      ask: (confirm) => {
        asking.current = { request: block.request, kind: choice.kind };
        return ask(confirmSpec(words, choice, confirm, block.command));
      },
    })
      .catch((error: Error) => {
        const elsewhere = error instanceof ApiError ? error.body.answered?.sentence : undefined;
        setProblem(elsewhere ?? failure(words, error));
      })
      .finally(() => {
        asking.current = null;
        setAnswering(false);
        refresh();
      });
  };

  const stop = () => {
    setStopping(true);
    setProblem(null);
    api
      .stop({ chat: id })
      .catch((error: Error) => setProblem(failure(words, error)))
      .finally(() => {
        setStopping(false);
        refresh();
      });
  };

  return (
    <Screen
      header={
        <header className="task-head">
          <div className="task-head-row">
            <IconLink icon="chevron-left" label={t('chats.back')} to="#/chats" />
            <div className="grow">
              <Title>{data?.row.title ?? ''}</Title>
              {data ? (
                <span className="meta">
                  <code>{data.row.project}</code> · {data.row.agent}
                </span>
              ) : null}
            </div>
            {data?.thread.busy ? <IconButton icon="square" label={t('chats.stop')} disabled={!online || stopping} onClick={stop} /> : null}
            {data ? <IconButton icon="ellipsis" label={t('chats.actions')} aria-haspopup="dialog" disabled={!online} onClick={() => setMenu(true)} /> : null}
          </div>
        </header>
      }
      foot={
        data?.thread.can_write ? (
          <Composer scope={`chat:${id}`} label={t('write.chat')} images={data.thread.accepts_images} send={(body) => api.chatMessage(id, body)} />
        ) : null
      }
    >
      <Loaded resource={chat}>
        {(view) => (
          <Thread thread={view.thread} older={view.cursor ? () => {
            older.current = true;
            chat.reload();
          } : undefined} scope={`chat:${id}`} task={null} chat={id} answer={answerHere} answering={answering || !chat.fresh}>
            {view.credit ? <CreditCard title={view.row.title} credit={view.credit} send={(body) => api.chatCredit(id, body)} /> : null}
            {problem ? (
              <Notice tone="danger" icon="triangle-alert">
                {problem}
              </Notice>
            ) : null}
          </Thread>
        )}
      </Loaded>
      {menu && data ? <ChatMenu chat={data.row} session={data.session} gone={() => go('#/chats', true)} onClose={() => setMenu(false)} /> : null}
      {sheet}
    </Screen>
  );
}

export function NewChat() {
  const words = useWords();
  const { t } = words;
  const online = useOnline();
  const choices = useResource('new-task', api.newTaskChoices);
  const store = draft('new-chat');
  const last = useStore(lastChoice);
  const current = useStore(store);
  const projects = choices.data?.projects ?? [];
  // A chat whose answer never came is asked again for the same project.
  const chosen = current.uncertain || (current.target.project ?? lastOr(projects, last.project)?.id ?? '');
  const offered = projects.some((other) => other.id === chosen);
  const ready = online && !current.sending && current.pending === 0 && offered && current.text.trim() !== '';

  const create = async () => {
    const { text, images } = store.get();
    aim(store, { project: chosen, runner: null });
    const created = await submit(
      store,
      (key, message, pictures) => api.createChat({ project: chosen, message: { key, text: message, images: pictures } }),
      (error) => failure(words, error, true),
      () => chosen,
    );
    if (!created) return;
    const { id, warning } = created.value;
    if (warning) keep(`chat:${id}`, { text, images }, warning);
    go(href('chats', id), true);
  };

  return (
    <Screen
      header={
        <header className="page-head">
          <IconLink icon="x" label={t('common.close')} to="#/chats" />
          <Title>{t('chats.new')}</Title>
          <span className="spacer" />
        </header>
      }
      foot={
        <Foot>
          {current.error ? (
            <Notice tone="danger" icon="triangle-alert">
              {current.error}
            </Notice>
          ) : null}
          <Button tone="primary" disabled={!ready} onClick={() => void create()}>
            {current.sending ? t('write.sending') : t(current.error ? 'common.retry' : 'chats.open')}
          </Button>
        </Foot>
      }
    >
      <Loaded resource={choices}>
        {() => (
          <div className="stacked">
            <label className="labelled">
              {t('chats.first_message')}
              <textarea
                className="field"
                rows={6}
                value={current.text}
                readOnly={current.sending}
                onChange={(event) => edit(store, { text: event.target.value })}
              />
            </label>
            <div className="attach">
              <PictureList store={store} />
              <PickPictures store={store} label={t('write.attach')} className="pick">
                {t('write.photo')}
              </PickPictures>
            </div>
            <label className="select-row card">
              <span>{t('new.project')}</span>
              <select
                value={offered ? chosen : ''}
                disabled={current.sending || current.uncertain !== null}
                onChange={(event) => {
                  rememberProject(event.target.value);
                  edit(store, { target: { project: event.target.value, runner: null } });
                }}
              >
                {offered ? null : <option value="">—</option>}
                {projects.map((other) => (
                  <option key={other.id} value={other.id}>
                    {other.name}
                  </option>
                ))}
              </select>
              <Icon name="chevron-right" size={18} />
            </label>
          </div>
        )}
      </Loaded>
    </Screen>
  );
}
