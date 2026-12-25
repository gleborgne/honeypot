// The Board: the digest, what waits for the human, then the rest of the tasks.

import { useLayoutEffect, useMemo, useRef, useState } from 'react';
import logo from '../../../../docs/honeypot-logo-simple.svg';
import { answer } from '../api/answer';
import { api } from '../api/client';
import { ApiError, mayHaveArrived } from '../api/http';
import type { BoardGroup } from '../api/types/BoardGroup';
import type { BoardView } from '../api/types/BoardView';
import type { Choice } from '../api/types/Choice';
import type { RequestCard } from '../api/types/RequestCard';
import type { RequestKind } from '../api/types/RequestKind';
import type { TaskRow } from '../api/types/TaskRow';
import { useWords } from '../i18n/strings';
import { refresh, useResource } from '../state/resource';
import { href } from '../state/router';
import { confirmSpec } from '../ui/confirm-answer';
import { Button, Disc, Empty, IconButton, IconLink, Notice, Progress } from '../ui/controls';
import { Icon, type IconName } from '../ui/icons';
import { Loaded, Nav, Screen, Title, useOnline } from '../ui/layout';
import { Markdown } from '../ui/markdown';
import { ARM_MS, useConfirm } from '../ui/sheet';
import { answerLost } from '../state/request-memory';
import { failure } from './failure';

export const KIND_ICON: Record<RequestKind, IconName> = {
  permission: 'hand',
  question: 'message-circle',
  plan_review: 'file-text',
  review: 'eye',
  step_failure: 'triangle-alert',
};

function Digest({ title, text }: { title: string; text: string }) {
  const [open, setOpen] = useState(false);
  return (
    <section className={`digest${open ? ' open' : ''}`}>
      <button type="button" aria-expanded={open} onClick={() => setOpen(!open)}>
        <Icon name="clock" size={18} />
        <strong>{title}</strong>
        <Icon name="chevron-down" size={18} />
      </button>
      <Markdown text={text} />
    </section>
  );
}

function CardMeta({ card }: { card: RequestCard }) {
  return (
    <span className={`meta${card.overdue ? ' alert' : ''}`}>{[card.project, card.since].filter(Boolean).join(' · ')}</span>
  );
}

interface Guard {
  /** Whether a tap on a quick answer counts. */
  open(): boolean;
}

/**
 * A card answered leaves the Board, and the next one slides under the same finger: right after the
 * cards moved, a tap is taken for the second of a double tap. Shared by all the cards, since the one
 * that was tapped is gone.
 */
function useShiftGuard(cards: RequestCard[]): Guard {
  const order = cards.map((card) => card.id).join('\n');
  const before = useRef(order);
  const quietUntil = useRef(0);
  useLayoutEffect(() => {
    if (before.current === order) return;
    before.current = order;
    quietUntil.current = Date.now() + ARM_MS;
  }, [order]);
  return useMemo(() => ({ open: () => Date.now() >= quietUntil.current }), []);
}

/** A harmless permission, answered without leaving the Board. */
function QuickCard({ card, fresh, guard }: { card: RequestCard; fresh: boolean; guard: Guard }) {
  const words = useWords();
  const { t } = words;
  const online = useOnline();
  const { sheet, ask } = useConfirm(!online || !fresh);
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<{ tone: 'ok' | 'danger'; text: string } | null>(null);
  const choices: Choice[] = (['deny', 'allow'] as const).map((kind) => ({
    kind,
    label: t(`request.${kind}`),
    blocked: null,
    primary: kind === 'allow',
    needs_text: false,
    confirm: null,
  }));

  const send = async (choice: Choice) => {
    if (!guard.open()) return;
    setBusy(true);
    setSaid(null);
    try {
      const done = await answer({
        choice,
        send: (body) => api.answer(card.id, body),
        ask: (confirm) => ask(confirmSpec(words, choice, confirm, card.command)),
      });
      if (done === 'sent') {
        setSaid({ tone: 'ok', text: t(`answered.${choice.kind}`) });
        refresh();
      }
    } catch (error) {
      // The screen of the request is not to say later that this answer did not go.
      if (mayHaveArrived(error)) answerLost(card.id);
      const elsewhere = error instanceof ApiError ? error.body.answered?.sentence : undefined;
      setSaid({ tone: 'danger', text: elsewhere ?? failure(words, error as Error) });
      refresh();
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="card waiting">
      <a className="ask-head" href={href('requests', card.id)}>
        <Disc icon={KIND_ICON[card.kind]} tone="accent" />
        <span className="stack grow">
          <strong>{card.task_title}</strong>
          <span className="subtle">{card.sentence}</span>
          <CardMeta card={card} />
        </span>
      </a>
      {card.command ? <code className="command">{card.command}</code> : null}
      {said ? (
        <Notice tone={said.tone} icon={said.tone === 'ok' ? 'check' : 'triangle-alert'}>
          {said.text}
        </Notice>
      ) : null}
      {said?.tone === 'ok' ? null : (
        <div className="buttons">
          {choices.map((choice) => (
            <Button key={choice.kind} tone={choice.primary ? 'primary' : 'secondary'} disabled={!online || !fresh || busy} onClick={() => void send(choice)}>
              {choice.label}
            </Button>
          ))}
        </div>
      )}
      {sheet}
    </div>
  );
}

function WaitCard({ card, fresh, guard }: { card: RequestCard; fresh: boolean; guard: Guard }) {
  const { t } = useWords();
  const online = useOnline();
  if (card.quick && card.kind === 'permission' && online) return <QuickCard card={card} fresh={fresh} guard={guard} />;
  return (
    <a className="card waiting wait-card" href={href('requests', card.id)}>
      <Disc icon={KIND_ICON[card.kind]} tone="accent" />
      <span className="stack grow">
        <strong>{card.task_title}</strong>
        <span className="subtle">{card.sentence}</span>
        <CardMeta card={card} />
        {card.held ? <span className="meta alert">{card.held}</span> : null}
        {online ? null : <span className="meta">{t('offline.no_answer')}</span>}
      </span>
      <Icon name="chevron-right" />
    </a>
  );
}

function Row({ row }: { row: TaskRow }) {
  return (
    <a className="card task-row" href={href('tasks', row.id)}>
      <strong>{row.title}</strong>
      <span className={row.alert ? 'alert' : 'subtle'}>{row.sentence}</span>
      {row.done === null ? null : <Progress done={row.done} label={row.title} />}
      <span className="split meta">
        <span>{[row.project, row.progress].filter(Boolean).join(' · ')}</span>
        <span>{row.agents || row.when}</span>
      </span>
    </a>
  );
}

const FOLD_ICON: Record<string, IconName> = {
  waiting: 'clock',
  later: 'folder',
  done_today: 'circle-check',
  done_earlier: 'circle-check',
  closed: 'folder',
};

function Fold({ group, open }: { group: BoardGroup; open: boolean }) {
  const [shown, setShown] = useState(false);
  const expanded = shown || open;
  return (
    <section>
      <h2 className="fold-head">
        <button type="button" className={`fold fold-${group.kind}`} aria-expanded={expanded} onClick={() => setShown(!expanded)}>
          <Icon name={FOLD_ICON[group.kind] ?? 'folder'} size={18} />
          <span className="grow">{group.title}</span>
          <span>{group.rows.length}</span>
          <Icon name={expanded ? 'chevron-down' : 'chevron-right'} size={18} />
        </button>
      </h2>
      {expanded ? (
        <div className="list">
          {group.rows.map((row) => (
            <Row key={row.id} row={row} />
          ))}
        </div>
      ) : null}
    </section>
  );
}

function matching(search: string): (...texts: (string | null)[]) => boolean {
  const wanted = search.trim().toLocaleLowerCase();
  return (...texts) => wanted === '' || texts.some((text) => text?.toLocaleLowerCase().includes(wanted));
}

function Content({ board, search, fresh }: { board: BoardView; search: string; fresh: boolean }) {
  const { t } = useWords();
  const online = useOnline();
  const match = matching(search);
  const requests = board.requests.filter((card) => match(card.task_title, card.project, card.sentence));
  const groups = board.groups
    .map((group) => ({
      ...group,
      rows: group.rows.filter((row) => !(group.kind === 'your_turn' && row.request !== null) && match(row.title, row.project)),
    }))
    .filter((group) => group.rows.length > 0);
  const yourTurn = groups.find((group) => group.kind === 'your_turn');
  const waiting = requests.length + (yourTurn?.rows.length ?? 0);
  // "Handle all" goes through everything: not offered while the search hides some.
  const first = search.trim() ? undefined : board.requests[0];
  const guard = useShiftGuard(requests);

  if (waiting === 0 && groups.length === 0) {
    return search.trim() ? <Empty title={t('board.no_match')} /> : <Empty title={t('board.empty_title')} text={t('board.empty_text')} />;
  }
  return (
    <>
      {waiting > 0 ? (
        <section className="section">
          <div className="section-head">
            <h2>{board.groups.find((group) => group.kind === 'your_turn')?.title ?? t('board.your_turn')}</h2>
            <span className="badge">{waiting}</span>
            <span className="grow" />
            {first && online ? (
              <a className="handle-all" href={href('requests', first.id)}>
                {t('board.handle_all')} <Icon name="chevron-right" size={18} />
              </a>
            ) : null}
          </div>
          {requests.map((card) => (
            <WaitCard key={card.id} card={card} fresh={fresh} guard={guard} />
          ))}
          {yourTurn?.rows.map((row) => <Row key={row.id} row={row} />)}
        </section>
      ) : null}
      {groups
        .filter((group) => group.kind === 'moving')
        .map((group) => (
          <section className="section" key={group.kind}>
            <h2 className="group-title">{group.title}</h2>
            {group.rows.map((row) => (
              <Row key={row.id} row={row} />
            ))}
          </section>
        ))}
      <div>
        {groups
          .filter((group) => group.kind !== 'your_turn' && group.kind !== 'moving')
          .map((group) => (
            <Fold key={group.kind} group={group} open={search.trim() !== ''} />
          ))}
      </div>
    </>
  );
}

export function Board() {
  const { t } = useWords();
  const online = useOnline();
  const board = useResource('board', api.board);
  const [search, setSearch] = useState<string | null>(null);
  const data = board.data;
  return (
    <Screen
      header={
        <header className="home-head">
          <img src={logo} alt="" width={34} height={34} />
          <Title>{data?.title ?? 'HoneyPot'}</Title>
          <IconButton
            icon={search === null ? 'search' : 'x'}
            label={t(search === null ? 'board.search' : 'board.close_search')}
            aria-expanded={search !== null}
            onClick={() => setSearch(search === null ? '' : null)}
          />
          <IconLink icon="settings" label={t('settings.title')} to="#/settings" />
        </header>
      }
      foot={<Nav on="tasks" waiting={{ tasks: (data?.requests.length ?? 0) > 0, chats: (data?.chats_waiting ?? 0) > 0 }} />}
    >
      {search === null ? null : (
        <input
          type="search"
          className="field"
          autoFocus
          aria-label={t('board.search')}
          placeholder={`${t('board.search')}…`}
          value={search}
          onChange={(event) => setSearch(event.target.value)}
        />
      )}
      {online ? null : <p className="subtle">{t('offline.explain')}</p>}
      <Loaded resource={board}>
        {(view) => (
          <>
            {view.digest && search === null ? <Digest title={view.digest.title} text={view.digest.text} /> : null}
            <Content board={view} search={search ?? ''} fresh={board.fresh} />
          </>
        )}
      </Loaded>
    </Screen>
  );
}
