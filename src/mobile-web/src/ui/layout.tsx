// The frame of every screen: a header, what scrolls, and what stays at the bottom.

import { useEffect, useLayoutEffect, useRef, type ReactNode } from 'react';
import { Busy, Unreachable } from '../api/http';
import { useWords } from '../i18n/strings';
import { connection } from '../state/connection';
import { refresh, type Resource } from '../state/resource';
import { useStore } from '../state/store';
import { tell, told, type Told as Message } from '../state/told';
import { Button, Empty } from './controls';
import { Icon } from './icons';
import { fadeIn } from '../state/appear';

/** `--motion-wait` of styles/motion.css: before it, the loading icon is not seen. */
const ICON_AFTER_MS = 150;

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
      <Told />
      {foot}
    </div>
  );
}

/** The messages that already came in: not again on a refresh or on another screen. */
const entered = new WeakSet<Message>();

/** What was just done, wherever the person went since. */
function Told() {
  const { t } = useWords();
  const last = useStore(told);
  const line = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const drawn = line.current;
    if (!drawn || !last || entered.has(last)) return;
    entered.add(last);
    drawn.classList.remove('told-enter');
    // Read once, so that the entry starts again for a message that follows another.
    void drawn.offsetWidth;
    drawn.classList.add('told-enter');
  }, [last]);
  if (!last) return null;
  const { undo } = last;
  return (
    <div className="told">
      <div ref={line} role={last.failed ? 'alert' : 'status'} data-failed={last.failed || undefined}>
        <span className="grow">{last.text}</span>
        {undo ? (
          <button type="button" onClick={() => (tell(null), undo())}>
            {last.label ?? t('common.undo')}
          </button>
        ) : null}
        {last.failed ? (
          <button type="button" onClick={() => tell(null)}>
            {t('common.close')}
          </button>
        ) : null}
      </div>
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

/**
 * Where the loading icon was seen, what takes its place fades in. An answer that came before the
 * icon did is drawn at once, and so is what was already read.
 */
function useWaited(there: boolean) {
  const ref = useRef<HTMLDivElement>(null);
  const waited = useRef<{ box: Element; kept: Set<Element>; since: number } | null>(null);
  useLayoutEffect(() => {
    const box = ref.current?.parentElement;
    if (box && !waited.current) {
      waited.current = { box, kept: new Set(box.children), since: performance.now() };
    } else if (there && waited.current) {
      const { box: at, kept, since } = waited.current;
      waited.current = null;
      if (performance.now() - since < ICON_AFTER_MS) return;
      for (const child of Array.from(at.children)) if (!kept.has(child)) fadeIn(child);
    }
  });
  return ref;
}

/** Draws what was read; while there is nothing, says why. */
export function Loaded<T>({ resource, children }: { resource: Resource<T>; children: (data: T) => ReactNode }) {
  const { t } = useWords();
  const { data, error } = resource;
  const waited = useWaited(data !== undefined);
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
    <div ref={waited} className="loading" role="status">
      <Icon name="loader-circle" size={24} />
      <span className="sr-only">{t('common.loading')}</span>
    </div>
  );
}
