// "Since your last visit": what is new, what is still to look at, and "All seen" with its undo.

import { useEffect, useRef, useState } from 'react';
import { api } from '../api/client';
import type { FilterView } from '../api/types/FilterView';
import type { SinceLine } from '../api/types/SinceLine';
import type { SinceView } from '../api/types/SinceView';
import { useWords } from '../i18n/strings';
import { refresh } from '../state/resource';
import { href } from '../state/router';
import { Button, Notice } from '../ui/controls';
import { Icon, type IconName } from '../ui/icons';
import { useOnline } from '../ui/layout';
import { failure } from './failure';
import { Story } from './story';
import { appear } from '../state/appear';

/** How long "Cancel" stays offered. */
export const UNDO_MS = 8000;

/** The counts of the band. */
const LOOK: Partial<Record<FilterView, { icon: IconName; tone: string }>> = {
  decisions: { icon: 'hand', tone: '' },
  finished: { icon: 'circle-check', tone: 'gl-good' },
  documents: { icon: 'file-text', tone: '' },
  circles: { icon: 'refresh-cw-off', tone: 'gl-alert' },
  points_to_check: { icon: 'list-checks', tone: '' },
  forgotten: { icon: 'circle-dashed', tone: '' },
};

/** The counts: a tap keeps only their tasks. */
function Counts({ lines }: { lines: SinceLine[] }) {
  return (
    <ul className="gl-counts">
      {lines.map((line) => (
        <li key={line.filter}>
          <a href={href('only', line.filter)}>
            <span className={LOOK[line.filter]?.tone}>
              <Icon name={LOOK[line.filter]?.icon ?? 'circle'} size={16} />
            </span>
            {line.text}
          </a>
        </li>
      ))}
    </ul>
  );
}

/** Said in place of what was just put away, for as long as it can be taken back. */
export function Undo({ text, undo, label = null }: {
  text: string;
  /** `null`: too late, or nothing to take back. */
  undo: (() => void) | null;
  /** The words of the button; `null`: "Cancel". */
  label?: string | null;
}) {
  const { t } = useWords();
  const button = useRef<HTMLButtonElement>(null);
  useEffect(() => button.current?.focus({ preventScroll: true }), []);
  return (
    <div ref={appear} className="gl-undo" role="status">
      <span className="grow">{text}</span>
      {undo ? (
        <button type="button" ref={button} className="link-btn" onClick={undo}>
          {label ?? t('common.cancel')}
        </button>
      ) : null}
    </div>
  );
}

/** "All seen", and the way back for a few seconds. */
export function useAllSeen() {
  const words = useWords();
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [old, setOld] = useState<string | null>(null);
  useEffect(() => {
    if (old === null) return;
    const timer = setTimeout(() => setOld(null), UNDO_MS);
    return () => clearTimeout(timer);
  }, [old]);

  const run = async (act: () => Promise<string | null>) => {
    setBusy(true);
    setProblem(null);
    try {
      setOld(await act());
    } catch (error) {
      setProblem(failure(words, error as Error));
    } finally {
      setBusy(false);
      refresh();
    }
  };
  return {
    busy,
    problem,
    done: old !== null,
    mark: () => void run(async () => (await api.seen()).old_mark),
    undo: () => void run(async () => (old === null ? null : (await api.undoSeen(old), null))),
  };
}

/** What became of "All seen", under the header or in the band. */
export function SeenSaid({ seen: { problem, done, undo } }: { seen: ReturnType<typeof useAllSeen> }) {
  const { t } = useWords();
  return (
    <>
      {problem ? (
        <Notice tone="danger" icon="triangle-alert">
          {problem}
        </Notice>
      ) : null}
      {done ? <Undo text={t('board.seen_done')} undo={undo} /> : null}
    </>
  );
}

export function Since({ since }: { since: SinceView }) {
  const { t } = useWords();
  const seen = useAllSeen();
  const [telling, setTelling] = useState(false);
  const online = useOnline();
  const offered = !seen.done && since.news.length > 0;

  return (
    <section className="card gl-since" aria-labelledby="since-title">
      <div className="gl-since-head">
        <h2 id="since-title">{t('board.since_title')}</h2>
        {since.when ? <span className="gl-small">{since.when}</span> : null}
      </div>
      {since.news.length > 0 ? <Counts lines={since.news} /> : <p className="gl-none">{t('board.since_none')}</p>}
      {since.standing.length > 0 ? (
        <>
          <hr />
          <h3 className="gl-small">{t('board.standing')}</h3>
          <Counts lines={since.standing} />
        </>
      ) : null}
      <SeenSaid seen={seen} />
      {since.story || offered ? (
        <div className="buttons gl-buttons">
          {since.story ? (
            <Button disabled={!online} aria-haspopup="dialog" onClick={() => setTelling(true)}>
              {since.story}
            </Button>
          ) : null}
          {offered ? (
            <Button disabled={seen.busy} onClick={seen.mark}>
              <Icon name="check-check" size={16} />
              {t('board.all_seen')}
            </Button>
          ) : null}
        </div>
      ) : null}
      {telling && since.story ? <Story title={since.story} onClose={() => setTelling(false)} /> : null}
    </section>
  );
}
