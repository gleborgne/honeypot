// Which screen to draw, and the life of the connection to the PC.

import { useEffect, useRef } from 'react';
import { api } from './api/client';
import { Busy, deviceKey, hurry, Unreachable } from './api/http';
import { useWords } from './i18n/strings';
import { Live, type SocketLike } from './live/socket';
import { markPaired, markUnpaired, pairing, wasPaired } from './state/connection';
import { forgetDrafts } from './state/draft';
import { forgetPass } from './state/pass';
import { forgetPointWords } from './state/points-done';
import { forgetTicks } from './state/remark-ticks';
import { forgetRequests } from './state/request-memory';
import { forgetReviews } from './state/review-message';
import { changed, expire, forgetData, invalidate, named, patched, refresh, stale, whenNamed } from './state/resource';
import { readTask } from './state/last-task';
import { chooseProject } from './state/project';
import { tell } from './state/told';
import { useRoute, type Route } from './state/router';
import { useStore } from './state/store';
import { Accounts } from './screens/accounts';
import { Agent } from './screens/agent';
import { AgentReview, AskReview, RemarkCode } from './screens/agent-review';
import { Board } from './screens/board';
import { Chat, NewChat } from './screens/chats';
import { Compare } from './screens/compare';
import { Document } from './screens/document';
import { NewAgent } from './screens/new-agent';
import { NewTask } from './screens/new-task';
import { Pairing, Revoked } from './screens/pairing';
import { Plan } from './screens/plan';
import { Repeat } from './screens/project-planned';
import { Project, Projects } from './screens/projects';
import { Point, PrivatePoint } from './screens/point';
import { Diff, RequestDiff } from './screens/reading';
import { Request } from './screens/request';
import { RequestEdit } from './screens/request-edit';
import { ReviewDiff, ReviewPartScreen } from './screens/review-code';
import { ReviewPoint } from './screens/review-request';
import { Settings } from './screens/settings';
import { Stopped, TurnsEnd } from './screens/stopped';
import { Task } from './screens/task';
import { Team } from './screens/team';
import { ToTry } from './screens/to-try';
import { Versions } from './screens/versions';
import { Button, Empty } from './ui/controls';
import { Icon } from './ui/icons';
import { useOnline } from './ui/layout';

export function eventsSocket(task?: string): SocketLike {
  const scheme = location.protocol === 'https:' ? 'wss' : 'ws';
  // A WebSocket takes no header of ours: the key goes with the protocols it offers.
  const key = deviceKey();
  const protocols = key === null ? ['hp'] : ['hp', `key.${key}`];
  const scope = task ? `?task=${encodeURIComponent(task)}` : '';
  return new WebSocket(`${scheme}://${location.host}/api/events${scope}`, protocols) as unknown as SocketLike;
}

/** The one task a screen shows; the others show something of all of them. */
function followed(route: Route): string | undefined {
  return route.name === 'task' || route.name === 'agent' || route.name === 'document' ? route.id : undefined;
}

/** While paired: listens to the PC, and reads again when the page comes back to the front. */
function useLive(active: boolean, task?: string): void {
  const follows = useRef<Live | null>(null);
  const shown = useRef(task);
  shown.current = task;
  useEffect(() => {
    if (!active) return;
    let pending: ReturnType<typeof setTimeout> | undefined;
    // The key the socket in use was opened with.
    let used: string | null = null;
    const open = (task?: string) => {
      used = deviceKey();
      return eventsSocket(task);
    };
    let disconnected = false;
    const live: Live = new Live(open, {
      changed: () => {
        disconnected = false;
        clearTimeout(pending);
        changed();
      },
      views: named,
      patched,
      stale,
      revoked: () => {
        // Another tab paired again since: listen with the new key.
        if (deviceKey() === used) markUnpaired();
        else live.start();
      },
      down: () => {
        if (disconnected) return;
        disconnected = true;
        clearTimeout(pending);
        pending = setTimeout(invalidate, 500);
      },
    });
    live.watch(shown.current);
    whenNamed(() => live.sync());
    follows.current = live;
    if (document.visibilityState === 'visible') live.start(true);
    const back = () => {
      clearTimeout(pending);
      expire();
      if (document.visibilityState !== 'visible') {
        live.stop();
        return;
      }
      // The screen is read at once, and the live connection opens at the same time: it compares
      // what the page holds with what is there then, so nothing that changed meanwhile is missed.
      disconnected = false;
      hurry();
      refresh();
      live.stop();
      live.start(true);
    };
    document.addEventListener('visibilitychange', back);
    addEventListener('online', back);
    return () => {
      clearTimeout(pending);
      follows.current = null;
      whenNamed(() => {});
      live.stop();
      document.removeEventListener('visibilitychange', back);
      removeEventListener('online', back);
    };
  }, [active]);
  useEffect(() => follows.current?.watch(task), [task]);
}

/** Once a minute while somebody looks: the PC works out from it when the last visit ended. */
export const PRESENT_MS = 60_000;

function usePresence(active: boolean): void {
  useEffect(() => {
    if (!active) return;
    const here = () => {
      if (document.visibilityState === 'visible') api.present();
    };
    here();
    const timer = setInterval(here, PRESENT_MS);
    document.addEventListener('visibilitychange', here);
    return () => {
      clearInterval(timer);
      document.removeEventListener('visibilitychange', here);
    };
  }, [active]);
}

export function screenFor(route: Route) {
  switch (route.name) {
    case 'board':
      return <Board only={route.only ?? null} />;
    case 'request':
      return <Request key={route.id} id={route.id} />;
    case 'stopped':
      return <Stopped key={route.id} task={route.id} />;
    case 'turns':
      return <TurnsEnd />;
    case 'task':
      return <Task key={route.id} id={route.id} tab={route.tab} />;
    case 'agent':
      return <Agent key={`${route.id}/${route.execution}/${route.agent}`} id={route.id} place={route} />;
    case 'document':
      return <Document key={`${route.id}/${route.document}/${route.version}`} id={route.id} name={route.document} version={route.version} />;
    case 'compare':
      return <Compare key={`${route.id}/${route.document}/${route.from}`} id={route.id} name={route.document} from={route.from} />;
    case 'review-point':
      return <ReviewPoint key={`${route.id}/${route.point}`} id={route.id} point={route.point} />;
    case 'review-part':
      return <ReviewPartScreen key={`${route.id}/${route.part}`} id={route.id} part={route.part} />;
    case 'review-diff':
      return <ReviewDiff key={`${route.id}/${route.what}`} id={route.id} what={route.what} />;
    case 'request-diff':
      return <RequestDiff key={route.id} id={route.id} />;
    case 'request-edit':
      return <RequestEdit key={route.id} id={route.id} />;
    case 'plan':
      return <Plan key={route.id} id={route.id} />;
    case 'diff':
      return <Diff id={route.id} />;
    case 'point':
      return <Point key={`${route.id}/${route.point}`} id={route.id} point={route.point} />;
    case 'private-point':
      return <PrivatePoint key={`${route.id}/${route.point}`} id={route.id} point={route.point} />;
    case 'agent-review':
      return <AgentReview key={route.id} id={route.id} />;
    case 'new-agent':
      return <NewAgent key={route.id} id={route.id} />;
    case 'ask-review':
      return <AskReview key={route.id} id={route.id} />;
    case 'remark-code':
      return <RemarkCode key={`${route.id}/${route.remark}`} id={route.id} remark={route.remark} />;
    case 'team':
      return <Team key={`${route.id}/${route.of ?? ''}`} id={route.id} of={route.of} />;
    case 'versions':
      return <Versions key={`${route.id}/${route.which}`} id={route.id} which={route.which} />;
    case 'projects':
      return <Projects />;
    case 'project':
      return <Project key={route.id} id={route.id} tab={route.tab} />;
    case 'repeat':
      return <Repeat key={`${route.id}/${route.repeat ?? ''}`} id={route.id} repeat={route.repeat} />;
    case 'chat':
      return <Chat key={route.id} id={route.id} />;
    case 'new-chat':
      return <NewChat key={route.project ?? ''} project={route.project} />;
    case 'accounts':
      return <Accounts />;
    case 'to-try':
      return <ToTry />;
    case 'new-task':
      return <NewTask />;
    case 'settings':
      return <Settings />;
  }
}

function checkSession(): void {
  // A phone that was paired reads its screen at once, beside the question: over a slow network, that
  // is one journey less before something shows. A refused key is heard of by `onHttp`.
  if (pairing.get() === 'unknown' && wasPaired() && deviceKey() !== null) pairing.set('paired');
  api.session().then(markPaired, (error: unknown) => {
    // The PC is away: an already paired phone opens on its screens, which say so.
    if ((error instanceof Unreachable || error instanceof Busy) && wasPaired()) pairing.set('paired');
  });
}

function Starting() {
  const { t } = useWords();
  const online = useOnline();
  useEffect(() => {
    const timer = setInterval(() => { if (!document.hidden) checkSession(); }, 5000);
    return () => clearInterval(timer);
  }, []);
  return (
    <div className="screen center">
      <Empty title={t(online ? 'common.loading' : 'offline.title')}>
        <Icon name={online ? 'loader-circle' : 'wifi-off'} size={24} />
        <Button onClick={checkSession}>{t('common.retry')}</Button>
      </Empty>
    </div>
  );
}

export function App() {
  const route = useRoute();
  const state = useStore(pairing);
  const { lang } = useWords();

  useEffect(checkSession, []);
  // What was read in the other language is read again.
  useEffect(() => refresh(), [lang]);
  useEffect(() => {
    if (state === 'revoked' || state === 'unpaired') {
      forgetData();
      forgetDrafts();
      forgetReviews();
      forgetRequests();
      forgetPass();
      forgetPointWords();
      forgetTicks();
      chooseProject(null);
      readTask(null);
      tell(null);
    }
  }, [state]);
  useLive(state === 'paired', followed(route));
  usePresence(state === 'paired');

  if (state === 'unknown') return <Starting />;
  if (state === 'revoked') return <Revoked />;
  if (state === 'unpaired') return <Pairing />;
  return screenFor(route);
}
