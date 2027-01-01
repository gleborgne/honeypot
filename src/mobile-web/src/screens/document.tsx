// A document of a task: who wrote it, the essential, its questions, its text, and what is done
// with a passage.

import { useEffect, useId, useRef, useState } from 'react';
import { api } from '../api/client';
import type { DocumentView } from '../api/types/DocumentView';
import { useWords } from '../i18n/strings';
import { useKeptFocus } from '../state/kept-focus';
import { useResource } from '../state/resource';
import { documentHref, go, href } from '../state/router';
import { Button, IconButton, Notice } from '../ui/controls';
import { Icon } from '../ui/icons';
import { Loaded, Screen, useOnline } from '../ui/layout';
import { Markdown } from '../ui/markdown';
import { Sheet } from '../ui/sheet';
import { Gestures } from './gestures';
import { Questions } from './questions';
import { Head } from './reading';
import { SendAnswers } from './send-answers';

/** The title is already at the top of the screen. */
export function withoutTitle(text: string, title: string): string {
  const [first = '', ...rest] = text.trimStart().split('\n');
  return first.replace(/^#\s+/, '').trim() === title.trim() && first.startsWith('#') ? rest.join('\n') : text;
}

function Versions({ id, name, view, close }: { id: string; name: string; view: DocumentView; close: () => void }) {
  const { t } = useWords();
  const title = useId();
  const newest = view.versions[0]?.version;
  return (
    <Sheet labelledBy={title} onClose={close}>
      <div className="writing-head">
        <h2 id={title}>{t('document.versions')}</h2>
        <IconButton icon="x" label={t('common.close')} onClick={close} />
      </div>
      <ul className="doc-blocks">
        {view.versions.map((version) => (
          <li key={version.version}>
            <button
              type="button"
              aria-current={version.shown ? 'true' : undefined}
              data-first={version.shown ? true : undefined}
              onClick={() => {
                close();
                // In place of this one: back leads to where the document was opened.
                go(documentHref(id, name, version.version === newest ? null : version.version), true);
              }}
            >
              <span className="grow">
                {version.title}
                <span className="gl-small">{version.detail}</span>
              </span>
              {version.shown ? <Icon name="check" size={18} /> : null}
            </button>
          </li>
        ))}
      </ul>
    </Sheet>
  );
}

function Top({ id, name, view }: { id: string; name: string; view: DocumentView }) {
  const { essential, since, old } = view;
  return (
    <>
      {old ? (
        <Notice tone="muted" icon="clock">
          {old.text}{' '}
          <a className="gl-link" href={documentHref(id, name)}>
            {old.go}
          </a>
        </Notice>
      ) : null}
      <p className="gl-small">{[view.signed, view.stale].flatMap((said) => (said ? [`${said}.`] : [])).join(' ')}</p>
      {essential || since ? (
        <dl className="lb-rows">
          {essential ? (
            <div>
              <dt>{essential.title}</dt>
              <dd>{essential.text}</dd>
            </div>
          ) : null}
          {since ? (
            <div>
              <dt>
                {since.title} ({since.from})
              </dt>
              <dd>{since.text}</dd>
              <dd>
                <a className="gl-link lb-link" href={href('tasks', id, 'documents', name, 'compare', String(since.version))}>
                  {since.see}
                </a>
              </dd>
            </div>
          ) : null}
        </dl>
      ) : null}
    </>
  );
}

/**
 * What is on screen does not move under the reader: a newer version is announced, and shown when
 * asked. What changed since the last reading stays too, although opening it is a reading.
 */
function useHeld(latest: DocumentView | undefined): { shown: DocumentView | null; newer: DocumentView | null; showNewer: () => void } {
  const [shown, setShown] = useState<DocumentView | null>(null);
  useEffect(() => {
    if (!latest) return;
    setShown((before) => {
      if (!before) return latest;
      if (before.version !== latest.version) return { ...before, decide: latest.decide };
      return { ...latest, since: before.since };
    });
  }, [latest]);
  const newer = shown && latest && latest.version !== shown.version ? latest : null;
  return { shown, newer, showNewer: () => setShown(newer) };
}

/** `version` null: the newest one. */
export function Document({ id, name, version }: { id: string; name: string; version: number | null }) {
  const { t } = useWords();
  useKeptFocus();
  const online = useOnline();
  const document = useResource(`document:${id}:${name}:${version ?? ''}`, () => api.document(id, name, version));
  const { shown, newer, showNewer } = useHeld(document.fresh ? document.data : undefined);
  const view = shown ?? document.data;
  const [versions, setVersions] = useState(false);
  const [choosing, setChoosing] = useState(false);
  const text = useRef<HTMLDivElement>(null);

  const read = shown && !shown.old ? shown.version : null;
  useEffect(() => {
    if (read !== null) api.documentRead(id, name, read);
  }, [id, name, read]);

  return (
    <Screen
      className="doc"
      header={
        <Head title={view?.title ?? ''} home={href('tasks', id)}>
          {view && view.versions.length > 1 ? (
            <button type="button" className="doc-version" aria-haspopup="dialog" onClick={() => setVersions(true)}>
              {view.version_label}
              <Icon name="chevron-down" size={16} />
            </button>
          ) : null}
        </Head>
      }
      foot={
        view ? (
          <>
          {view.decide ? <SendAnswers task={id} questions={view.decide.cards} fresh={document.fresh} /> : null}
          <Gestures
            task={id}
            name={name}
            version={view.version}
            gestures={view.gestures}
            box={text}
            choosing={choosing}
            chosen={() => setChoosing(false)}
          />
          </>
        ) : null
      }
    >
      <Loaded resource={{ ...document, data: view }}>
        {(view) => (
          <>
            {newer ? (
              <>
                <Notice tone="muted" icon="file-text">
                  {t('document.newer')}
                </Notice>
                <Button onClick={showNewer}>{t('document.show_newer')}</Button>
              </>
            ) : null}
            <Top id={id} name={name} view={view} />
            {view.decide ? (
              <section className="gl-list">
                <div className="gl-group">
                  <h2>{view.decide.title}</h2>
                  {view.decide.left ? <span className="gl-small">{view.decide.left}</span> : null}
                </div>
                <Questions task={id} questions={view.decide.cards} here />
              </section>
            ) : null}
            <hr className="doc-line" />
            <div ref={text} className="doc-text">
              <Markdown text={withoutTitle(view.text, view.title)} />
            </div>
            {view.gestures.length > 0 ? (
              <button type="button" className="gl-quiet" disabled={!online} onClick={() => setChoosing(true)}>
                {t('document.react')}
              </button>
            ) : null}
          </>
        )}
      </Loaded>
      {versions && view ? <Versions id={id} name={name} view={view} close={() => setVersions(false)} /> : null}
    </Screen>
  );
}
