// "What happened?": the concierge tells it, when asked.

import { useCallback, useEffect, useId, useState } from 'react';
import { api } from '../api/client';
import type { StoryView } from '../api/types/StoryView';
import { useWords } from '../i18n/strings';
import { Button, Notice } from '../ui/controls';
import { Icon } from '../ui/icons';
import { useOnline } from '../ui/layout';
import { Markdown } from '../ui/markdown';
import { Sheet } from '../ui/sheet';
import { failure } from './failure';
import { useAppearWhen } from '../state/appear';

/** Its links open a task: the sheet leaves with the Board. */
export function Story({ title, onClose }: { title: string; onClose: () => void }) {
  const words = useWords();
  const { t } = words;
  const online = useOnline();
  const id = useId();
  const [story, setStory] = useState<StoryView | null>(null);
  const [busy, setBusy] = useState(true);
  const [problem, setProblem] = useState<string | null>(null);
  const written = useAppearWhen<HTMLDivElement>(!busy);

  const ask = useCallback(() => {
    let gone = false;
    setBusy(true);
    setProblem(null);
    api
      .story()
      .then(
        (told) => gone || setStory(told),
        (error: Error) => gone || setProblem(failure(words, error)),
      )
      .finally(() => gone || setBusy(false));
    return () => void (gone = true);
    // Asked again by the button only: it costs the concierge some work.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  useEffect(ask, [ask]);

  const again = story?.again ?? (problem ? t('common.retry') : null);
  return (
    <Sheet labelledBy={id} onClose={onClose}>
      <h2 id={id} className="lb-story-title">
        {title}
      </h2>
      <div ref={written} className="lb-story" aria-busy={busy} aria-live="polite">
        {busy ? (
          <p className="lb-now">
            <Icon name="loader-circle" size={18} />
            <span>{t('story.writing')}</span>
          </p>
        ) : null}
        {problem ? (
          <Notice tone="danger" icon="triangle-alert">
            {problem}
          </Notice>
        ) : null}
        {story && !busy ? (
          <>
            <Markdown text={story.text} />
            {story.author ? <p className="gl-small">{story.author}</p> : null}
          </>
        ) : null}
      </div>
      <div className="buttons gl-buttons">
        {again && !busy ? (
          <Button disabled={!online} onClick={() => void ask()}>
            {again}
          </Button>
        ) : null}
        <Button data-first onClick={onClose}>
          {t('common.close')}
        </Button>
      </div>
    </Sheet>
  );
}
