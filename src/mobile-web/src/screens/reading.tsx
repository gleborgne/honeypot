// What is only read: a document of a task, and its changes.

import { useState } from 'react';
import { api } from '../api/client';
import type { DiffFileView } from '../api/types/DiffFileView';
import { useWords } from '../i18n/strings';
import { useResource } from '../state/resource';
import { href } from '../state/router';
import { Empty, IconButton } from '../ui/controls';
import { Icon } from '../ui/icons';
import { Loaded, Screen, Title } from '../ui/layout';
import { Markdown } from '../ui/markdown';

/** Back to where the reader came from: a request or the task. */
function Head({ title, task }: { title: string; task: string }) {
  const { t } = useWords();
  const back = () => (history.length > 1 ? history.back() : location.assign(href('tasks', task)));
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
    <Screen header={<Head title={document.data?.title ?? ''} task={id} />}>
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

export function Diff({ id }: { id: string }) {
  const { t } = useWords();
  const diff = useResource(`diff:${id}`, () => api.diff(id));
  return (
    <Screen header={<Head title={t('diff.title')} task={id} />}>
      <Loaded resource={diff}>
        {(view) =>
          view.files.length === 0 ? (
            <Empty title={t('diff.empty')} />
          ) : (
            <>
              {view.files.map((file) => (
                <File key={file.path} file={file} open={view.files.length <= 5} />
              ))}
              {view.cut ? <p className="note">{t('diff.cut')}</p> : null}
            </>
          )
        }
      </Loaded>
    </Screen>
  );
}
