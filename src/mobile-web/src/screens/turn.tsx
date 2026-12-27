// What the screens of one pass share: where this one is, how to skip it, and where to go next.

import { useState } from 'react';
import { api } from '../api/client';
import type { TeamPlace } from '../api/types/TeamPlace';
import { useWords } from '../i18n/strings';
import { END, markPassed, passing, placeOf, type Place } from '../state/pass';
import { useResource } from '../state/resource';
import { go } from '../state/router';
import { ButtonLink, IconLink } from '../ui/controls';
import { Title } from '../ui/layout';

/** Leaves this one for later: it comes back only when the person asks for it, at the end. */
export function skip(turn: string, { next }: Place): void {
  markPassed(turn);
  go(next.kind === 'turn' ? next.to : END, true);
}

export function useWhere({ tasks, requests, several }: Place): { task: string | null; request: string | null } {
  const { t } = useWords();
  return {
    task: tasks && several ? t(tasks.holds ? 'turns.position' : 'turns.aside', { n: tasks.n, total: tasks.total }) : null,
    request: requests ? t('turns.request', { n: requests.n, total: requests.total }) : null,
  };
}

export function SkipButton({ turn, place }: { turn: string; place: Place }) {
  const { t } = useWords();
  if (!place.several) return null;
  return (
    <button type="button" className="link-btn" onClick={() => skip(turn, place)}>
      {t('request.skip')}
    </button>
  );
}

export function TurnHead({ turn, place }: { turn: string; place: Place }) {
  const { t } = useWords();
  const where = useWhere(place);
  const { tasks } = place;
  return (
    <header className="queue-head">
      <IconLink icon="x" label={t('common.close')} to="#/" />
      <div className="queue-where">
        <Title>{where.task ?? t('request.title')}</Title>
        {where.request ? <span className="meta">{where.request}</span> : null}
      </div>
      {place.several ? <SkipButton turn={turn} place={place} /> : <span className="spacer" />}
      {tasks && tasks.total > 1 ? (
        <div className="queue-bar" aria-hidden="true">
          {Array.from({ length: tasks.total }, (_, index) => (
            <span key={index} className={index < tasks.n ? 'on' : ''} />
          ))}
        </div>
      ) : null}
    </header>
  );
}

export function NextTurn({ next }: { next: Place['next'] }) {
  const { t } = useWords();
  const words = next.kind === 'end' ? 'turns.see_left' : next.kind === 'tasks' ? 'request.back_to_tasks' : next.to.startsWith(`${END}/`) ? 'turns.next' : 'request.next';
  return (
    <ButtonLink tone="primary" to={next.to}>
      {t(words)}
    </ButtonLink>
  );
}

function SkipThisTeam({ task, request, place }: { task: string; request: string | null; place: TeamPlace }) {
  const board = useResource('board', api.board).data;
  const turn = request ?? board?.requests.find((card) => card.task === task && card.team === place)?.id;
  return turn === undefined ? null : <SkipButton turn={turn} place={placeOf(board, turn)} />;
}

/** What a team asks has screens of its own, which are also opened outside of a pass. */
export function SkipTeam(props: { task: string; request: string | null; place: TeamPlace }) {
  // As it was when the screen opened: the person may have come from the page of the task.
  const [active] = useState(passing);
  return active ? <SkipThisTeam {...props} /> : <span className="spacer" />;
}
