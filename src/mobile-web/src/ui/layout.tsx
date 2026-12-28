// The frame of every screen: a header, what scrolls, and what stays at the bottom.

import { useEffect, useRef, type ReactNode } from 'react';
import { Busy, Unreachable } from '../api/http';
import { useWords } from '../i18n/strings';
import { connection } from '../state/connection';
import { refresh, type Resource } from '../state/resource';
import { useStore } from '../state/store';
import { Button, Empty } from './controls';
import { Icon, type IconName } from './icons';

export function useOnline(): boolean {
  return useStore(connection).online;
}

/** The hour as the PC writes it: "10 h 24", "10:24". */
export function timeOf(at: number, lang: string): string {
  const date = new Date(at);
  const minutes = String(date.getMinutes()).padStart(2, '0');
  return lang === 'fr' ? `${date.getHours()}\u00a0h\u00a0${minutes}` : `${date.getHours()}:${minutes}`;
}

function OfflineBanner() {
  const { t, lang } = useWords();
  const { online, lastSeen } = useStore(connection);
  if (online) return null;
  return (
    <div className="offline" role="status">
      <Icon name="cloud-off" size={16} />
      <span>{lastSeen === null ? t('offline.title') : t('offline.band', { time: timeOf(lastSeen, lang) })}</span>
      <button type="button" className="offline-retry" onClick={refresh}>
        {t('common.retry')}
      </button>
    </div>
  );
}

export function Screen({ header, children, foot, className = '' }: { header?: ReactNode; children: ReactNode; foot?: ReactNode; className?: string }) {
  const online = useOnline();
  return (
    <div className={`screen ${className}${online ? '' : ' lost'}`}>
      {header}
      <OfflineBanner />
      <main className="body" data-scroll>
        {children}
      </main>
      {foot}
    </div>
  );
}

/** The heading of a screen, focused when the screen opens so that it is read out. */
export function Title({ children, className = 'title' }: { children: ReactNode; className?: string }) {
  const ref = useRef<HTMLHeadingElement>(null);
  useEffect(() => ref.current?.focus({ preventScroll: true }), []);
  return (
    <h1 ref={ref} tabIndex={-1} className={className}>
      {children}
    </h1>
  );
}

export function Foot({ children }: { children: ReactNode }) {
  return <div className="foot">{children}</div>;
}

const TABS = [
  { id: 'tasks', icon: 'list-todo', label: 'nav.tasks', to: '#/' },
  { id: 'new', icon: 'square-plus', label: 'nav.new', to: '#/new' },
  { id: 'chats', icon: 'messages-square', label: 'nav.chats', to: '#/chats' },
  { id: 'accounts', icon: 'gauge', label: 'nav.accounts', to: '#/accounts' },
] as const satisfies readonly { id: string; icon: IconName; label: string; to: string }[];

export function Nav({ on, waiting }: { on: 'tasks' | 'chats' | 'accounts'; waiting: { tasks?: boolean; chats?: boolean } }) {
  const { t } = useWords();
  return (
    <nav className="nav" aria-label={t('nav.label')}>
      {TABS.map((tab) => {
        const dot = tab.id !== 'new' && tab.id !== 'accounts' && waiting[tab.id];
        return (
          <a key={tab.id} href={tab.to} aria-current={tab.id === on ? 'page' : undefined}>
            <span className="nav-icon">
              <Icon name={tab.icon} size={22} />
              {dot ? <span className="nav-dot" /> : null}
            </span>
            {t(tab.label)}
            {dot ? <span className="sr-only">, {t('nav.waiting')}</span> : null}
          </a>
        );
      })}
    </nav>
  );
}

/** Draws what was read; while there is nothing, says why. */
export function Loaded<T>({ resource, children }: { resource: Resource<T>; children: (data: T) => ReactNode }) {
  const { t } = useWords();
  const { data, error } = resource;
  if (data !== undefined) return <>{children(data)}</>;
  if (error) {
    const text =
      error instanceof Unreachable ? t('offline.explain') : error instanceof Busy ? t('offline.busy') : error.message || t('common.failed');
    return (
      <Empty title={text}>
        <Button onClick={resource.reload}>{t('common.retry')}</Button>
      </Empty>
    );
  }
  return (
    <div className="loading" role="status">
      <Icon name="loader-circle" size={24} />
      <span className="sr-only">{t('common.loading')}</span>
    </div>
  );
}
