// The changes of a task, or those a request is about.

import { useCallback, useEffect, useState, type ReactNode } from 'react';
import { api } from '../api/client';
import { ApiError } from '../api/http';
import type { DiffFileView } from '../api/types/DiffFileView';
import type { DiffView } from '../api/types/DiffView';
import { useWords } from '../i18n/strings';
import { showCode } from '../state/request-memory';
import { useResource } from '../state/resource';
import { href } from '../state/router';
import { Button, Empty, IconButton, Notice } from '../ui/controls';
import { Icon } from '../ui/icons';
import { Loaded, Screen, Title } from '../ui/layout';
import { reveal } from '../state/appear';

/** Back to where the reader came from: a request or the task. */
export function Head({ title, home, children }: { title: string; home: string; children?: ReactNode }) {
  const { t } = useWords();
  const back = () => (history.length > 1 ? history.back() : location.assign(home));
  return (
    <header className="page-head">
      <IconButton icon="chevron-left" label={t('common.back')} onClick={back} />
      <Title>{title}</Title>
      {children ?? <span className="spacer" />}
    </header>
  );
}

/** `at`: the line the reader comes for. */
function File({ file, open, at = null }: { file: DiffFileView; open: boolean; at?: number | null }) {
  const [shown, setShown] = useState(open);
  const reach = useCallback((line: HTMLElement | null) => line?.scrollIntoView?.({ block: 'center' }), []);
  return (
    <section className="diff-file">
      <h2>
        <button type="button" aria-expanded={shown} onClick={(event) => reveal(event.currentTarget.closest('section'), () => setShown(!shown))}>
          <Icon name={shown ? 'chevron-down' : 'chevron-right'} size={18} />
          <span className="grow">{file.path}</span>
          <code className="added">+{file.added}</code>
          <code className="removed">−{file.removed}</code>
        </button>
      </h2>
      {shown ? (
        <pre tabIndex={0}>
          {file.lines.map((line, index) => (
            <span key={index} ref={index === at ? reach : undefined} className={`line-${line.kind}${index === at ? ' line-at' : ''}`}>
              {line.kind === 'added' ? '+' : line.kind === 'removed' ? '−' : line.kind === 'context' ? ' ' : ''}
              {line.text}
              {'\n'}
            </span>
          ))}
        </pre>
      ) : null}
    </section>
  );
}

export function Files({ view, at = null }: { view: DiffView; at?: number | null }) {
  const { t } = useWords();
  if (view.files.length === 0) return <Empty title={t('diff.empty')} />;
  return (
    <>
      {view.files.map((file, index) => (
        <File key={file.path} file={file} open={view.files.length <= 5} at={index === 0 ? at : null} />
      ))}
      {view.cut ? <p className="note">{t('diff.cut')}</p> : null}
    </>
  );
}

/**
 * The changes a request is about. What is on screen does not move under the reader: a newer state
 * of the code is announced, and shown when asked.
 */
export function RequestDiff({ id }: { id: string }) {
  const { t } = useWords();
  const diff = useResource(`request-diff:${id}`, () => api.requestDiff(id));
  const [shown, setShown] = useState<DiffView | null>(null);
  const latest = diff.fresh ? diff.data : undefined;
  useEffect(() => {
    if (!latest || shown) return;
    setShown(latest);
    showCode(id, latest.seen);
  }, [latest, shown, id]);
  const newer = shown !== null && latest !== undefined && latest.seen !== shown.seen;
  return (
    <Screen header={<Head title={t('diff.title')} home={href('requests', id)} />}>
      {diff.error instanceof ApiError ? (
        <Notice tone="danger" icon="triangle-alert">
          {diff.error.message}
        </Notice>
      ) : (
        <>
          {newer ? (
            <>
              <Notice tone="danger" icon="triangle-alert">
                {t('diff.newer')}
              </Notice>
              <Button
                onClick={() => {
                  setShown(latest);
                  showCode(id, latest.seen);
                }}
              >
                {t('diff.show_newer')}
              </Button>
            </>
          ) : null}
          {shown ? <Files view={shown} /> : <Loaded resource={diff}>{() => null}</Loaded>}
        </>
      )}
    </Screen>
  );
}

export function Diff({ id }: { id: string }) {
  const { t } = useWords();
  const diff = useResource(`diff:${id}`, () => api.diff(id));
  return (
    <Screen header={<Head title={t('diff.title')} home={href('tasks', id)} />}>
      <Loaded resource={diff}>{(view) => <Files view={view} />}</Loaded>
    </Screen>
  );
}
