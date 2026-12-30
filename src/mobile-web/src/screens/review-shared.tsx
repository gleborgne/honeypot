// What the screens of a guided review share: the reading of it, the icon of a state, a criterion,
// and what was just typed or done.

import { useLayoutEffect } from 'react';
import { api } from '../api/client';
import { ApiError } from '../api/http';
import type { GuidedCriterion } from '../api/types/GuidedCriterion';
import type { GuidedState } from '../api/types/GuidedState';
import type { GuidedView } from '../api/types/GuidedView';
import { useWords } from '../i18n/strings';
import { adopt } from '../state/review-message';
import { reviewChanged } from '../state/request-memory';
import { useResource, type Resource } from '../state/resource';
import { href } from '../state/router';
import { ButtonLink, Notice } from '../ui/controls';
import { Icon, type IconName } from '../ui/icons';
import { Loaded } from '../ui/layout';

export function reviewHref(id: string, ...rest: (string | number)[]): string {
  return href('requests', id, ...(rest.length ? ['review', ...rest.map(String)] : []));
}

/** The screens left from the summary go back to it, without one more entry in the history. */
let fromSummary = false;

export function leftSummary(): void {
  fromSummary = true;
}

export function backToSummary(id: string): void {
  if (fromSummary && history.length > 1) history.back();
  else location.replace(reviewHref(id));
}

/** `changed`: the code is no longer what the person was shown first, on any screen of the review. */
export function useReview(id: string): Resource<GuidedView> & { changed: boolean } {
  const review = useResource(`review:${id}`, () => api.review(id));
  const changed = review.data ? reviewChanged(id, review.data.seen, review.data.documents, review.fresh) : false;
  const draft = review.data?.draft;
  // Before the screen shows: a quick tap would find the message not read yet.
  useLayoutEffect(() => {
    if (draft) adopt(id, draft);
  }, [id, draft]);
  return { ...review, changed };
}

/** In the foot, with the buttons it is about: the way to see the code as it is now. */
export function CodeMoved({ id }: { id: string }) {
  const { t } = useWords();
  return (
    <>
      <Notice tone="danger" icon="triangle-alert">
        {t('request.code_changed')}
      </Notice>
      <a className="row-card" href={href('requests', id, 'diff')}>
        <Icon name="file-text" />
        <span className="grow">{t('task.changes')}</span>
        <Icon name="chevron-right" size={18} />
      </a>
    </>
  );
}

/** Why the request cannot be read any more, when it was answered. */
export function goneText(review: Resource<GuidedView>, gone: string): string | null {
  const error = review.error instanceof ApiError ? review.error : null;
  return error?.body.answered?.sentence ?? (error?.code === 'unknown_request' ? gone : null);
}

/** Draws the review once read; a request answered meanwhile says so, with the way out. */
export function Reviewed({ review, children }: { review: Resource<GuidedView>; children: (view: GuidedView) => React.ReactNode }) {
  const { t } = useWords();
  const gone = goneText(review, t('request.gone'));
  if (gone !== null) {
    return (
      <div className="stacked">
        <Notice tone="ok" icon="check">
          {gone}
        </Notice>
        <ButtonLink tone="primary" to="#/">
          {t('request.back_to_tasks')}
        </ButtonLink>
      </div>
    );
  }
  return <Loaded resource={review}>{children}</Loaded>;
}

export const STATE_ICONS: Record<GuidedState, IconName> = {
  to_check: 'circle-question-mark',
  good: 'check',
  redo: 'undo-2',
  to_resume: 'circle',
  unchanged: 'check',
};

/** `here`: the request being read, to which there is no link to give. */
export function Criterion({ row, request }: { row: GuidedCriterion; request: string }) {
  const icon: IconName = row.passed === null ? 'circle' : row.passed ? 'circle-check' : 'triangle-alert';
  return (
    <li className={`met-${row.passed}`}>
      <Icon name={icon} />
      <span>
        {row.text}
        <span className="meta">{row.said}</span>
        {row.note ? <span className="meta">{row.note}</span> : null}
        {row.points && row.open !== null ? (
          <a className="rv-criterion-open" href={reviewHref(request, row.open)} onClick={leftSummary}>
            {row.points}
          </a>
        ) : row.points ? (
          <span className="meta">{row.points}</span>
        ) : null}
      </span>
    </li>
  );
}
