// The chats: the list, one chat, and a new one.

import { useState } from 'react';
import { answer } from '../api/answer';
import { api } from '../api/client';
import { ApiError } from '../api/http';
import type { ChatRow } from '../api/types/ChatRow';
import { useWords } from '../i18n/strings';
import { draft, edit, submit } from '../state/draft';
import { refresh, useResource } from '../state/resource';
import { go, href } from '../state/router';
import { useStore } from '../state/store';
import { confirmSpec } from '../ui/confirm-answer';
import { Button, Empty, IconButton, IconLink, Notice } from '../ui/controls';
import { Icon } from '../ui/icons';
import { Foot, Loaded, Nav, Screen, Title, useOnline } from '../ui/layout';
import { PickPictures, PictureList } from '../ui/pictures';
import { useConfirm } from '../ui/sheet';
import { Composer } from './composer';
import { failure } from './failure';
import { Thread, type AnswerHere } from './thread';

function Row({ chat }: { chat: ChatRow }) {
  const { t } = useWords();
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
    </li>
  );
}

export function Chats() {
  const { t } = useWords();
  const chats = useResource('chats', api.chats);
  const board = useResource('board', api.board);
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
            tasks: (board.data?.requests.length ?? 0) > 0,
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
                <Row key={chat.id} chat={chat} />
              ))}
            </ul>
          )
        }
      </Loaded>
    </Screen>
  );
}

export function Chat({ id }: { id: string }) {
  const words = useWords();
  const { t } = words;
  const online = useOnline();
  const chat = useResource(`chat:${id}`, () => api.chat(id));
  const { sheet, ask } = useConfirm();
  const [answering, setAnswering] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [stopping, setStopping] = useState(false);
  const data = chat.data;

  const answerHere: AnswerHere = (block, choice) => {
    setAnswering(true);
    setProblem(null);
    answer({
      choice,
      send: (body) => api.chatAnswer(id, block.request, body),
      ask: (confirm) => ask(confirmSpec(words, choice, confirm, block.command)),
    })
      .catch((error: Error) => {
        const elsewhere = error instanceof ApiError ? error.body.answered?.sentence : undefined;
        setProblem(elsewhere ?? failure(words, error));
      })
      .finally(() => {
        setAnswering(false);
        refresh();
      });
  };

  const stop = () => {
    setStopping(true);
    setProblem(null);
    api
      .stopChat(id)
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
          <Thread thread={view.thread} scope={`chat:${id}`} task={null} answer={answerHere} answering={answering}>
            {problem ? (
              <Notice tone="danger" icon="triangle-alert">
                {problem}
              </Notice>
            ) : null}
          </Thread>
        )}
      </Loaded>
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
  const current = useStore(store);
  const [project, setProject] = useState<string | null>(null);
  const projects = choices.data?.projects ?? [];
  const chosen = project ?? projects[0]?.id ?? '';
  const ready = online && !current.sending && chosen !== '' && current.text.trim() !== '';

  const create = async () => {
    const created = await submit(
      store,
      (key, text, images) => api.createChat({ project: chosen, message: { key, text, images } }),
      (error) => failure(words, error),
    );
    if (created) go(href('chats', created.value.id), true);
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
              <PictureList pictures={current.images} remove={(index) => edit(store, { images: current.images.filter((_, i) => i !== index) })} />
              <PickPictures
                label={t('write.attach')}
                className="pick"
                have={current.images.length}
                add={(more) => edit(store, { images: [...store.get().images, ...more] })}
              >
                {t('write.photo')}
              </PickPictures>
            </div>
            <label className="select-row card">
              <span>{t('new.project')}</span>
              <select
                value={chosen}
                onChange={(event) => {
                  setProject(event.target.value);
                  edit(store, {});
                }}
              >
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
