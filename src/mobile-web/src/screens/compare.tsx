// What changed in a document since one of its versions.

import { useEffect, useRef, useState } from 'react';
import { api } from '../api/client';
import type { ComparedView } from '../api/types/ComparedView';
import type { ExplainedView } from '../api/types/ExplainedView';
import type { WordView } from '../api/types/WordView';
import { useWords } from '../i18n/strings';
import { useResource } from '../state/resource';
import { documentHref } from '../state/router';
import { ButtonLink } from '../ui/controls';
import { Icon } from '../ui/icons';
import { Loaded, Screen } from '../ui/layout';
import { Markdown } from '../ui/markdown';
import { withoutTitle } from './document';
import { Head } from './reading';

/** Word by word, the passage is plain text: the mark of its line says nothing there. */
const LINE_MARK = /^\s*(?:[-*+]|\d+[.)]|#{1,6})\s+/;

function Words({ words }: { words: WordView[] }) {
  return (
    <p>
      {words.map((word, index) => {
        const text = index === 0 ? word.text.replace(LINE_MARK, '') : word.text;
        if (word.change === 'added') return <ins key={index}>{text}</ins>;
        if (word.change === 'removed') return <del key={index}>{text}</del>;
        return <span key={index}>{text}</span>;
      })}
    </p>
  );
}

function Part({ part, title }: { part: ComparedView; title: string }) {
  const { t } = useWords();
  switch (part.kind) {
    case 'heading':
      return withoutTitle(part.text, title).trim() ? <Markdown text={part.text} /> : null;
    case 'same':
      return (
        <details className="doc-same">
          <summary>
            <Icon name="chevron-right" size={16} />
            {part.label}
          </summary>
          <Markdown text={part.text} />
        </details>
      );
    case 'changed':
      return (
        <div className="doc-part doc-changed">
          <span className="gl-small">{t('compare.changed')}</span>
          <Words words={part.words} />
        </div>
      );
    default:
      return (
        <div className={`doc-part doc-${part.kind}`}>
          <span className="gl-small">{t(`compare.${part.kind}`)}</span>
          <Markdown text={part.text} />
        </div>
      );
  }
}

/**
 * Asked once for each version compared: it costs the concierge some work. `version`: the one on the
 * screen. What was said of another one is not shown.
 */
function useExplained(id: string, name: string, from: number, version: number | undefined, fresh: boolean) {
  const [explained, setExplained] = useState<ExplainedView | 'asking' | null>(null);
  const about = useRef<number | null>(null);
  useEffect(() => {
    if (version === undefined || !fresh || about.current === version) return;
    about.current = version;
    setExplained('asking');
    const answer = (said: ExplainedView | null) => {
      // Asked again since, about a newer version.
      if (about.current !== version) return;
      // The document moved on meanwhile: this is already about what the screen is about to show.
      if (said) about.current = said.version;
      setExplained(said);
    };
    // Without it the changes are still on the screen.
    api.explain(id, name, from).then(answer, () => answer(null));
  }, [id, name, from, version, fresh]);
  return explained === 'asking' || explained?.version === version ? explained : null;
}

export function Compare({ id, name, from }: { id: string; name: string; from: number }) {
  const { t } = useWords();
  const compared = useResource(`compare:${id}:${name}:${from}`, () => api.compare(id, name, from));
  const explained = useExplained(id, name, from, compared.data?.version, compared.fresh);
  const said = explained === 'asking' ? null : explained;
  const back = documentHref(id, name);
  return (
    <Screen className="doc" header={<Head title={compared.data?.document ?? ''} home={back} />}>
      <Loaded resource={compared}>
        {(view) => (
          <>
            <p className="gl-small">{view.text}</p>
            <section className="doc-said" aria-live="polite">
              <h2>{view.title}</h2>
              {said?.text ? <Markdown text={said.text} /> : null}
              {explained === 'asking' ? (
                <p className="lb-now gl-small">
                  <Icon name="loader-circle" size={16} />
                  <span>{t('compare.explaining')}</span>
                </p>
              ) : null}
              <p className="gl-small">{said?.detail ?? view.detail}</p>
            </section>
            <hr className="doc-line" />
            {view.parts.map((part, index) => (
              <Part key={index} part={part} title={view.document} />
            ))}
            <ButtonLink to={back}>{view.leave}</ButtonLink>
          </>
        )}
      </Loaded>
    </Screen>
  );
}
