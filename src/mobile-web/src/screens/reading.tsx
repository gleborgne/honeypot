// What is only read: a document of a task, and its changes.

import { useEffect, useState } from 'react';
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
import { Markdown } from '../ui/markdown';

/** Back to where the reader came from: a request or the task. */
function Head({ title, home }: { title: string; home: string }) {
  const { t } = useWords();
  const back = () => (history.length > 1 ? history.back() : location.assign(home));
  return (
    <header className="page-head">
      <IconButton icon="chevron-left" label={t('common.back')} onClick={back} />
      <Title>{title}</Title>
      <span className="spacer" />
    </header>
  );
}

export function Document({ id, name }: { id: string; name: string }) {
  const document = useResource(`document:${id}:${name}`, () => api.document(id, name));
  return (
    <Screen header={<Head title={document.data?.title ?? ''} home={href('tasks', id)} />}>
      <Loaded resource={document}>{(view) => <Markdown text={view.text} />}</Loaded>
    </Screen>
  );
}

function File({ file, open }: { file: DiffFileView; open: boolean }) {
  const [shown, setShown] = useState(open);
  return (
    <section className="diff-file">
      <h2>
        <button type="button" aria-expanded={shown} onClick={() => setShown(!shown)}>
          <Icon name={shown ? 'chevron-down' : 'chevron-right'} size={18} />
          <span className="grow">{file.path}</span>
          <code className="added">+{file.added}</code>
          <code className="removed">−{file.removed}</code>
        </button>
      </h2>
      {shown ? (
        <pre tabIndex={0}>
          {file.lines.map((line, index) => (
            <span key={index} className={`line-${line.kind}`}>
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

function Files({ view }: { view: DiffView }) {
  const { t } = useWords();
  if (view.files.length === 0) return <Empty title={t('diff.empty')} />;
  return (
    <>
      {view.files.map((file) => (
        <File key={file.path} file={file} open={view.files.length <= 5} />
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
