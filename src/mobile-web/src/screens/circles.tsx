// The alert "goes in circles": why, its attempts, and what to do about it.

import { useCallback, useEffect, useRef, useState } from 'react';
import { api } from '../api/client';
import type { CirclesView } from '../api/types/CirclesView';
import { useWords } from '../i18n/strings';
import { refresh } from '../state/resource';
import { Button, ButtonLink, Notice } from '../ui/controls';
import { Icon } from '../ui/icons';
import { useOnline } from '../ui/layout';
import { failure } from './failure';
import { Undo } from './since';
import { reveal } from '../state/appear';

/** The alert is really hidden after that: until then, nothing was asked of the PC. */
export const HIDE_MS = 6000;
const LAST_ATTEMPTS = 3;

/** Hides an alert, with a few seconds to change one's mind. Leaving the page does not lose it. */
function useHiding(alert: string) {
  const words = useWords();
  const [hiding, setHiding] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const waiting = useRef<{ timer: ReturnType<typeof setTimeout>; send: () => void } | null>(null);
  const cancel = useCallback(() => {
    clearTimeout(waiting.current?.timer);
    waiting.current = null;
    setHiding(false);
  }, []);
  const hide = () => {
    const send = () => {
      clearTimeout(waiting.current?.timer);
      waiting.current = null;
      api.hideAlert(alert).then(refresh, (error: Error) => {
        setHiding(false);
        setProblem(failure(words, error));
      });
    };
    setProblem(null);
    setHiding(true);
    waiting.current = { timer: setTimeout(send, HIDE_MS), send };
  };
  useEffect(() => {
    const flush = () => waiting.current?.send();
    addEventListener('pagehide', flush);
    return () => {
      removeEventListener('pagehide', flush);
      flush();
    };
  }, []);
  return { hiding, problem, hide, cancel };
}

/**
 * `write` puts the cursor in the message box; `null`: nobody reads the messages. `agent`: where the
 * agent is, when its page is not this one.
 */
export function Circles({ circles, write, agent = null }: { circles: CirclesView; write: (() => void) | null; agent?: string | null }) {
  const { t } = useWords();
  const online = useOnline();
  const [all, setAll] = useState(false);
  const { hiding, problem, hide, cancel } = useHiding(circles.alert);
  const count = circles.attempts.length;
  if (hiding) {
    return (
      <section className="card">
        <Undo text={t('task.alert_hidden')} undo={cancel} />
      </section>
    );
  }
  return (
    <section className="card gl-card card-alert">
      <div className="gl-head gl-alert">
        <Icon name={count > 0 ? 'refresh-cw-off' : 'triangle-alert'} size={20} />
        <h2 className="gl-title lb-whole">{circles.title}</h2>
      </div>
      <p>{circles.reason}</p>
      <div hidden={count === 0}>
        <ul>
          {circles.attempts.slice(0, all ? count : LAST_ATTEMPTS).map((attempt, index) => (
            <li className="gl-try" key={index}>
              <span className="gl-num">{attempt.time}</span>
              <span className="gl-alert">
                <Icon name="circle-x" size={16} />
              </span>
              <span>{attempt.line}</span>
            </li>
          ))}
        </ul>
        {count > LAST_ATTEMPTS ? (
          <button type="button" className="gl-link" aria-expanded={all} onClick={(event) => reveal(event.currentTarget.parentElement?.querySelector('ul'), () => setAll(!all))}>
            {all ? t('task.less_attempts') : t('task.see_attempts', { count })}
          </button>
        ) : null}
      </div>
      {problem ? (
        <Notice tone="danger" icon="triangle-alert">
          {problem}
        </Notice>
      ) : null}
      {agent || write ? (
        <div className="buttons gl-buttons">
          {agent ? (
            <ButtonLink tone="primary" to={agent}>
              {t('task.see_agent')}
            </ButtonLink>
          ) : null}
          {write ? (
            <Button disabled={!online} onClick={write}>
              {t('task.write_agent')}
            </Button>
          ) : null}
        </div>
      ) : null}
      <button type="button" className="gl-quiet" disabled={!online} onClick={hide}>
        {t('task.hide_alert')}
      </button>
    </section>
  );
}
