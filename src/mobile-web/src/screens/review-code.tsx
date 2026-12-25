// The code of a guided review: what a request or a part of the rest changed, and its diff.

import { useEffect, useState } from 'react';
import { api } from '../api/client';
import { ApiError } from '../api/http';
import type { DiffView } from '../api/types/DiffView';
import type { GuidedCode } from '../api/types/GuidedCode';
import { useWords } from '../i18n/strings';
import { useResource } from '../state/resource';
import { href } from '../state/router';
import { Notice } from '../ui/controls';
import { Icon } from '../ui/icons';
import { Loaded, Screen } from '../ui/layout';
import { Files, Head } from './reading';
import { Reviewed, leftSummary, reviewHref, useReview } from './review-shared';

/** Lines of the first file shown beside the request. */
const PREVIEW = 8;

function Preview({ view }: { view: DiffView }) {
  const file = view.files[0];
  if (!file) return null;
  const lines = file.lines.filter((line) => line.kind !== 'hunk');
  const first = lines.findIndex((line) => line.kind !== 'context');
  const shown = lines.slice(Math.max(0, first - 1), Math.max(0, first - 1) + PREVIEW);
  return (
    <>
      <code className="rv-path">{file.path}</code>
      <pre className="rv-preview" tabIndex={0}>
        {shown.map((line, index) => (
          <span key={index} className={`line-${line.kind}`}>
            {line.kind === 'added' ? '+ ' : line.kind === 'removed' ? '− ' : '  '}
            {line.text}
            {'\n'}
          </span>
        ))}
      </pre>
    </>
  );
}

/** The first lines of the diff; nothing when it cannot be read, the button says why. */
function FirstLines({ id, what }: { id: string; what: string }) {
  const diff = useResource(`review-diff:${id}:${what}`, () => api.reviewDiff(id, what));
  const [shown, setShown] = useState<DiffView | null>(null);
  useEffect(() => {
    if (diff.data && diff.fresh) setShown(diff.data);
  }, [diff.data, diff.fresh]);
  const view = shown ?? diff.data;
  return view ? <Preview view={view} /> : null;
}

export function CodeBlock({ code, request, what, preview = false }: { code: GuidedCode; request: string; what: string; preview?: boolean }) {
  return (
    <section className="section rv-code">
      <div className="rv-head">
        <h3>{code.title}</h3>
        {code.count ? <span className="meta">{code.count}</span> : null}
      </div>
      {/* Said first: what follows is read with that in mind. */}
      {code.mixed ? (
        <Notice tone="muted" icon="triangle-alert">
          {code.mixed}
        </Notice>
      ) : null}
      {code.notes.map((note) => (
        <Notice key={note} tone="muted" icon="triangle-alert">
          {note}
        </Notice>
      ))}
      {/* Beside the request the count above is enough. */}
      {code.summary && !(preview && code.count) ? <p className="subtle">{code.summary}</p> : null}
      {preview && code.open ? (
        <FirstLines id={request} what={what} />
      ) : (
        <ul className="rv-files">
          {code.files.map((file) => (
            <li key={file.path}>
              <code>{file.path}</code>
              <span className="meta">{[file.lines, file.by_hand].filter(Boolean).join(' · ')}</span>
            </li>
          ))}
        </ul>
      )}
      {code.open ? (
        <a className="btn btn-secondary" href={reviewHref(request, 'diff', what)} onClick={leftSummary}>
          {code.open}
        </a>
      ) : null}
    </section>
  );
}

export function ReviewPartScreen({ id, part }: { id: string; part: string }) {
  const { t } = useWords();
  const review = useReview(id);
  const found = review.data?.parts.find((one) => one.class === part);
  return (
    <Screen header={<Head title={t('review.title')} home={href('requests', id)} />}>
      <Reviewed review={review}>
        {() =>
          found ? (
            <CodeBlock code={found.code} request={id} what={part} />
          ) : (
            <Notice tone="muted" icon="file-text">
              {t('diff.empty')}
            </Notice>
          )
        }
      </Reviewed>
    </Screen>
  );
}

export function ReviewDiff({ id, what }: { id: string; what: string }) {
  const { t } = useWords();
  const diff = useResource(`review-diff:${id}:${what}`, () => api.reviewDiff(id, what));
  return (
    <Screen header={<Head title={t('diff.title')} home={href('requests', id)} />}>
      {diff.error instanceof ApiError && !diff.data ? (
        <>
          <Notice tone="danger" icon="triangle-alert">
            {diff.error.message}
          </Notice>
          <a className="row-card" href={href('requests', id, 'diff')}>
            <Icon name="file-text" />
            <span className="grow">{t('task.changes')}</span>
            <Icon name="chevron-right" size={18} />
          </a>
        </>
      ) : (
        <Loaded resource={diff}>{(view) => <Files view={view} />}</Loaded>
      )}
    </Screen>
  );
}
