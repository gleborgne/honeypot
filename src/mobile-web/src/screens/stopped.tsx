// A task that stopped without asking anything, in the pass of "Handle all", and the end of that pass.

import { useMemo, useRef, useState } from 'react';
import { api } from '../api/client';
import type { BoardView } from '../api/types/BoardView';
import type { StoppedCard } from '../api/types/StoppedCard';
import type { StoppedKind } from '../api/types/StoppedKind';
import type { TurnView } from '../api/types/TurnView';
import { useWords } from '../i18n/strings';
import { leftOf, markAnswered, passAgain, placeOf, taskKey, turnHref } from '../state/pass';
import { refresh, useResource } from '../state/resource';
import { go, href } from '../state/router';
import { Button, ButtonLink, IconLink, Notice } from '../ui/controls';
import { Icon, type IconName } from '../ui/icons';
import { Foot, Loaded, Screen, Title, useOnline } from '../ui/layout';
import { ARM_MS } from '../ui/sheet';
import { failure } from './failure';
import type { Guard } from './quick-answer';
import { NextTurn, TurnHead } from './turn';

export const STOPPED_ICON: Record<StoppedKind, IconName> = { failed: 'triangle-alert', interrupted: 'pause', look: 'eye' };

/** Makes the run go on. `resumed` is told once the PC took it. */
export function ResumeButton({ card, fresh, guard, resumed }: { card: Pick<StoppedCard, 'task' | 'execution'>; fresh: boolean; guard: Guard; resumed: () => void }) {
  const words = useWords();
  const online = useOnline();
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const resume = async () => {
    if (!guard.open()) return;
    setBusy(true);
    setProblem(null);
    try {
      await api.control(card.task, { action: 'resume', confirmed: false, execution: card.execution });
      resumed();
    } catch (error) {
      setProblem(failure(words, error as Error));
    } finally {
      setBusy(false);
      refresh();
    }
  };
  return (
    <>
      {problem ? (
        <Notice tone="danger" icon="triangle-alert">
          {problem}
        </Notice>
      ) : null}
      <Button tone="primary" disabled={!online || !fresh || busy} onClick={() => void resume()}>
        {words.t('stopped.resume')}
      </Button>
    </>
  );
}

/** On the Board: goes on from here when that is all there is to do, else leads to what happened. */
export function StoppedAnswer({ card, fresh, guard }: { card: StoppedCard; fresh: boolean; guard: Guard }) {
  const { t } = useWords();
  const [resumed, setResumed] = useState(false);
  if (resumed) {
    return (
      <Notice tone="ok" icon="check">
        {t('stopped.resumed')}
      </Notice>
    );
  }
  return card.can_resume ? (
    <ResumeButton card={card} fresh={fresh} guard={guard} resumed={() => setResumed(true)} />
  ) : (
    <div className="buttons gl-buttons">
      <ButtonLink tone="secondary" to={href('tasks', card.task)}>
        {t(`stopped.see_${card.kind}`)}
      </ButtonLink>
    </div>
  );
}

/** Right after the screen changed, a tap is taken for the second of a double tap on "Skip". */
function useArmed(): Guard {
  return useMemo(() => {
    const from = Date.now() + ARM_MS;
    return { open: () => Date.now() >= from };
  }, []);
}

export function Stopped({ task }: { task: string }) {
  const { t } = useWords();
  const board = useResource('board', api.board);
  const key = taskKey(task);
  const place = placeOf(board.data, key);
  const now = board.data?.stopped.find((card) => card.task === task) ?? null;
  // Once it no longer waits it leaves the Board: what was on screen stays, with what became of it.
  const last = useRef<StoppedCard | null>(null);
  if (now) last.current = now;
  const card = now ?? last.current;
  const [resumed, setResumed] = useState(false);
  const guard = useArmed();
  const over = resumed ? t('stopped.resumed') : now ? null : t('turns.gone');
  return (
    <Screen className="request" header={<TurnHead turn={key} place={place} />}>
      <Loaded resource={board}>
        {() => (
          <>
            <div className="stacked">
              {card ? (
                <>
                  <a className="task-link" href={href('tasks', task)} aria-label={t('request.open_task', { title: card.title })}>
                    <span className="grow">
                      <strong>{card.title}</strong>
                      <br />
                      {[card.project, card.when].filter(Boolean).join(' · ')}
                    </span>
                    <Icon name="chevron-right" size={18} />
                  </a>
                  <span className="gl-kind">
                    <Icon name={STOPPED_ICON[card.kind]} size={14} />
                    {t(`stopped.${card.kind}`)}
                  </span>
                  <h2 className={`big${over ? ' muted' : ''}`}>{card.sentence}</h2>
                </>
              ) : null}
              {over ? (
                <Notice tone="ok" icon="check">
                  {over}
                </Notice>
              ) : null}
            </div>
            <Foot>
              {over || !card ? (
                <NextTurn next={place.next} />
              ) : (
                <>
                  <ButtonLink tone={card.can_resume ? 'secondary' : 'primary'} to={href('tasks', task)}>
                    {t(`stopped.see_${card.kind}`)}
                  </ButtonLink>
                  {card.can_resume ? (
                    <ResumeButton
                      card={card}
                      fresh={board.fresh}
                      guard={guard}
                      resumed={() => {
                        markAnswered(key);
                        setResumed(true);
                      }}
                    />
                  ) : null}
                </>
              )}
            </Foot>
          </>
        )}
      </Loaded>
    </Screen>
  );
}

function Line({ turn, board }: { turn: TurnView; board: BoardView }) {
  const request = board.requests.find((card) => card.id === turn.request);
  const stopped = board.stopped.find((card) => card.task === turn.task);
  const title = request?.task_title ?? stopped?.title ?? '';
  return (
    <a className="row-card" href={turnHref(turn, board)}>
      <span className="stack grow">
        <span>{title}</span>
        <span className="subtle">{request?.sentence ?? stopped?.sentence}</span>
      </span>
      <Icon name="chevron-right" size={18} />
    </a>
  );
}

function Left({ board }: { board: BoardView }) {
  const { t, plural } = useWords();
  const { lines, passed } = leftOf(board);
  const stopped = lines.filter((turn) => turn.request === null).length;
  return (
    <>
      <div className="stacked">
        <h2 className="big">{lines.length > 0 ? plural('turns.left', lines.length) : t('turns.nothing_left')}</h2>
        {passed > 0 ? <p>{plural('turns.passed', passed)}</p> : null}
        {stopped > 0 ? <p>{plural('turns.stopped', stopped)}</p> : null}
        {lines.map((turn) => (
          <Line key={turn.task} turn={turn} board={board} />
        ))}
      </div>
      <Foot>
        <ButtonLink tone={lines.length > 0 ? 'secondary' : 'primary'} to="#/">
          {t('request.back_to_tasks')}
        </ButtonLink>
        {lines.length > 0 ? (
          <Button tone="primary" onClick={() => go(passAgain(board), true)}>
            {t('turns.again')}
          </Button>
        ) : null}
      </Foot>
    </>
  );
}

/** The end of a pass: what still waits, what was skipped included. */
export function TurnsEnd() {
  const { t } = useWords();
  const board = useResource('board', api.board);
  return (
    <Screen
      className="request"
      header={
        <header className="queue-head">
          <IconLink icon="x" label={t('common.close')} to="#/" />
          <Title>{t('turns.end')}</Title>
          <span className="spacer" />
        </header>
      }
    >
      <Loaded resource={board}>{(view) => <Left board={view} />}</Loaded>
    </Screen>
  );
}
