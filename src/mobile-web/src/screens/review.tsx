// The start of a guided review: the report of the batch, the requests to check, the rest of the
// code and the criteria, and at the bottom the two answers.

import { useEffect, useState } from 'react';
import type { GuidedBatch } from '../api/types/GuidedBatch';
import type { GuidedRest } from '../api/types/GuidedRest';
import type { GuidedRow } from '../api/types/GuidedRow';
import type { GuidedView } from '../api/types/GuidedView';
import type { RequestView } from '../api/types/RequestView';
import { useWords } from '../i18n/strings';
import { markAnswered, type Place } from '../state/pass';
import { href } from '../state/router';
import { ButtonLink, IconButton, Notice } from '../ui/controls';
import { Icon } from '../ui/icons';
import { Foot, Screen, Title } from '../ui/layout';
import { Markdown } from '../ui/markdown';
import { useSaid } from './points-parts';
import { Report } from './logbook';
import { HandEdits } from './request-parts';
import { useAnswer } from './review-send';
import { NextTurn, SkipButton, useWhere } from './turn';
import { Criterion, Reviewed, STATE_ICONS, leftSummary, reviewHref, useReview } from './review-shared';
import { appear, reveal } from '../state/appear';

function Batch({ batch }: { batch: GuidedBatch }) {
  return (
    <section className="card rv-batch">
      <div className="rv-head">
        <h2>{batch.title}</h2>
        <span className="meta">{batch.took}</span>
      </div>
      {batch.text.map((line) => (
        <Markdown key={line} text={line} />
      ))}
      <span className="meta">{batch.author}</span>
      {batch.rows.map((row) => (
        <div key={row.label}>
          <h3 className="meta">{row.label}</h3>
          {row.lines.map((line) => (
            <Markdown key={line} text={line} />
          ))}
        </div>
      ))}
      {batch.facts.length > 0 || batch.reviewer ? (
        <ul className="rv-facts">
          {batch.facts.map((fact) => (
            <li key={fact.text} className={fact.passed === false ? 'alert' : undefined}>
              <Icon name={fact.passed === null ? 'file-pen' : fact.passed ? 'circle-check' : 'triangle-alert'} size={16} />
              {fact.text}
            </li>
          ))}
          {batch.reviewer ? (
            <li className={batch.reviewer.good ? undefined : 'alert'}>
              <Icon name={batch.reviewer.good ? 'circle-check' : 'triangle-alert'} size={16} />
              {batch.reviewer.text}
            </li>
          ) : null}
        </ul>
      ) : null}
    </section>
  );
}

function Row({ row, request }: { row: GuidedRow; request: string }) {
  return (
    <li>
      <a className={`rv-row rv-${row.state}`} href={reviewHref(request, row.point)} onClick={leftSummary}>
        <Icon name={STATE_ICONS[row.state]} size={18} />
        <span className="grow">
          <span className="rv-row-title">
            <span className="pt-number">{row.number}</span>
            {row.title}
          </span>
          <span className="meta">{[row.word, row.moved].filter(Boolean).join(' · ')}</span>
        </span>
        <Icon name="chevron-right" size={18} />
      </a>
    </li>
  );
}

function Requests({ view, request }: { view: GuidedView; request: string }) {
  const [unfolded, setUnfolded] = useState(false);
  const list = view.requests;
  if (!list) return null;
  return (
    <section className="section">
      <h2 className="rv-title">
        {list.title} <span>{list.count}</span>
      </h2>
      <ul className="card rv-card">
        {list.rows.map((row) => (
          <Row key={row.point} row={row} request={request} />
        ))}
        {list.folded ? (
          <li>
            <button type="button" className="rv-row" aria-expanded={unfolded} onClick={(event) => reveal(event.currentTarget.closest('ul'), () => setUnfolded(!unfolded))}>
              <Icon name={unfolded ? 'chevron-down' : 'chevron-right'} size={18} />
              <span className="grow">{list.folded.text}</span>
            </button>
          </li>
        ) : null}
        {unfolded ? list.folded?.rows.map((row) => <Row key={row.point} row={row} request={request} />) : null}
      </ul>
    </section>
  );
}

function Rest({ rest, request }: { rest: GuidedRest; request: string }) {
  const [shown, setShown] = useState(false);
  return (
    <section className="section">
      <h2 className="rv-title">
        {rest.title} <span>{rest.count}</span>
      </h2>
      <ul className="card rv-card">
        <li>
          <button type="button" className="rv-row" aria-expanded={shown} onClick={(event) => reveal(event.currentTarget.closest('ul'), () => setShown(!shown))}>
            <Icon name="file-code" size={18} />
            <span className="grow">{rest.parts}</span>
            <Icon name={shown ? 'chevron-down' : 'chevron-right'} size={18} />
          </button>
        </li>
        {shown
          ? rest.rows.map((row) => (
              <li key={row.class}>
                <a className="rv-row rv-sub" href={reviewHref(request, 'code', row.class)} onClick={leftSummary}>
                  <span className="grow">
                    {row.label}
                    {row.by_hand ? <span className="meta">{row.by_hand}</span> : null}
                  </span>
                  <span className="meta">{row.count}</span>
                  <Icon name="chevron-right" size={18} />
                </a>
              </li>
            ))
          : null}
      </ul>
      {rest.note ? <p className="meta">{rest.note}</p> : null}
    </section>
  );
}

function Body({ id, view, request, gone, next, fresh, changed }: {
  id: string;
  view: GuidedView;
  request: RequestView;
  gone: string | null;
  next: Place['next'];
  fresh: boolean;
  changed: boolean;
}) {
  const { t } = useWords();
  const said = useSaid(view.card.task);
  const answer = useAnswer(id, view, fresh, changed, request.review?.blocking ?? null);
  const over = answer.done !== null;
  useEffect(() => {
    if (over) markAnswered(id);
  }, [over]);
  const elsewhere = answer.done ? null : gone;
  const nextLink = <NextTurn next={next} />;
  return (
    <>
      <div className="stacked">
        <a className="task-link" href={href('tasks', view.card.task)} aria-label={t('request.open_task', { title: view.card.task_title })}>
          <span className="grow">
            <strong>{view.card.task_title}</strong>
            <br />
            {[view.subtitle, view.card.since].filter(Boolean).join(' · ')}
          </span>
          <Icon name="chevron-right" size={18} />
        </a>
        {view.batch ? <Batch batch={view.batch} /> : null}
        <Requests view={view} request={id} />
        {view.rest ? <Rest rest={view.rest} request={id} /> : null}
        {view.criteria ? (
          <section className="section">
            <h2 className="rv-title">
              {view.criteria.title} <span>{view.criteria.count}</span>
            </h2>
            <ul className="criteria">
              {view.criteria.rows.map((row) => (
                <Criterion key={row.text} row={row} request={id} />
              ))}
            </ul>
          </section>
        ) : null}
        {request.hand_edits ? <HandEdits part={request.hand_edits} /> : null}
        {request.result ? <Report report={request.result} task={view.card.task} changes={href('requests', id, 'diff')} /> : null}
        {view.unreadable ? (
          <Notice tone="danger" icon="triangle-alert">
            {view.unreadable}
          </Notice>
        ) : (
          <a className="row-card" href={href('requests', id, 'diff')}>
            <Icon name="file-text" />
            <span className="grow">{view.whole}</span>
            <Icon name="chevron-right" size={18} />
          </a>
        )}
      </div>
      <Foot>
        {said}
        {answer.done ? (
          <>
            <p ref={appear} className="done" role="status">
              <Icon name="check" /> {answer.done.text}
            </p>
            {answer.done.task ? <ButtonLink to={href('tasks', answer.done.task.id)}>{answer.done.task.label}</ButtonLink> : null}
            {nextLink}
          </>
        ) : elsewhere !== null ? (
          <>
            <Notice tone="ok" icon="check">
              {elsewhere}
            </Notice>
            {nextLink}
          </>
        ) : (
          answer.foot
        )}
      </Foot>
      {answer.sheets}
    </>
  );
}

export function ReviewSummary({ id, request, gone, place }: {
  id: string;
  request: RequestView;
  gone: string | null;
  /** Where it is among what waits. */
  place: Place;
}) {
  const { t } = useWords();
  const review = useReview(id);
  const where = useWhere(place);
  const position = [where.task, where.request].filter(Boolean).join(' · ');
  const back = () => (history.length > 1 ? history.back() : location.assign('#/'));
  return (
    <Screen
      className="request review"
      header={
        <header className="rv-bar">
          <IconButton icon="chevron-left" label={t('common.back')} onClick={back} />
          <div className="grow">
            <Title>{t('review.title')}</Title>
            {position ? <span className="meta">{position}</span> : null}
          </div>
          <SkipButton turn={id} place={place} />
        </header>
      }
    >
      {review.data ? (
        <Body id={id} view={review.data} request={request} gone={gone} next={place.next} fresh={review.fresh} changed={review.changed} />
      ) : (
        <Reviewed review={review}>{() => null}</Reviewed>
      )}
    </Screen>
  );
}
