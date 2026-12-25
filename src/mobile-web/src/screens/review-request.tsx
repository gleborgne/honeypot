// One request of a guided review, alone on its screen: what was asked, the answer, its proof, the
// code changed, and at the bottom the two buttons.

import { useEffect, useId, useState } from 'react';
import { api } from '../api/client';
import type { GuidedButton } from '../api/types/GuidedButton';
import type { GuidedRequest } from '../api/types/GuidedRequest';
import type { GuidedView } from '../api/types/GuidedView';
import { useWords } from '../i18n/strings';
import { draft } from '../state/draft';
import { sayDone } from '../state/points-done';
import { shownOf } from '../state/request-memory';
import { go, href } from '../state/router';
import { Button, IconButton, Notice } from '../ui/controls';
import { Icon } from '../ui/icons';
import { Foot, Screen, Title, useOnline } from '../ui/layout';
import { Markdown } from '../ui/markdown';
import { Shots } from '../ui/point-photos';
import { Sheet } from '../ui/sheet';
import { Place } from '../ui/place';
import { FormSheet, useSaid, useSend, type Written } from './points-parts';
import { CodeBlock } from './review-code';
import { CodeMoved, Criterion, Reviewed, backToSummary, reviewHref, useReview } from './review-shared';

function Said({ title, text, icon }: { title: string; text: string; icon?: 'circle-check' }) {
  return (
    <section className="rv-said">
      <h3 className="meta">{title}</h3>
      <div className={icon ? 'with-icon rv-proof' : undefined}>
        {icon ? <Icon name={icon} size={18} /> : null}
        <Markdown text={text} />
      </div>
    </section>
  );
}

function Words({ id, page }: { id: string; page: GuidedRequest }) {
  return (
    <>
      <div className="rv-top">
        <p className="meta">{page.name}</p>
        <h2 className="rv-name">{page.title}</h2>
        <p className="sr-only">{page.word}</p>
      </div>
      {page.sent_back ? <Said title={page.sent_back.who} text={page.sent_back.text} /> : null}
      {page.asked || page.place || page.pictures.length > 0 ? (
        <section className="rv-said">
          <h3 className="meta">{page.asked_title}</h3>
          {page.asked ? <Markdown text={page.asked.text} /> : null}
          {page.place ? <Place place={page.place} /> : null}
          <Shots list={page.pictures} />
        </section>
      ) : null}
      {page.answer ? <Said title={page.answer_title} text={page.answer} /> : null}
      {page.proof && page.proof_title ? <Said title={page.proof_title} text={page.proof} icon="circle-check" /> : null}
      <Shots list={page.shown} />
      {page.agent ? (
        <Notice tone={page.agent.passed ? 'ok' : 'danger'} icon={page.agent.passed ? 'circle-check' : 'triangle-alert'}>
          {page.agent.text}
          {page.agent.note ? <span className="rv-line">{page.agent.note}</span> : null}
        </Notice>
      ) : null}
      {page.criteria.length > 0 ? (
        <ul className="criteria">
          {page.criteria.map((row) => (
            <Criterion key={row.text} row={row} request={id} />
          ))}
        </ul>
      ) : null}
      {page.opinion ? <Said title={page.opinion.who} text={page.opinion.text} /> : null}
      <CodeBlock code={page.code} request={id} what={String(page.point)} preview />
    </>
  );
}

function Progress({ page }: { page: GuidedRequest }) {
  const progress = page.progress;
  if (!progress) return null;
  return (
    <div className="rv-progress" aria-hidden="true">
      {progress.done.map((done, index) => (
        <span key={index} className={done ? 'done' : index + 1 === progress.at ? 'on' : ''} />
      ))}
    </div>
  );
}

function Page({ id, view, page, fresh, changed }: { id: string; view: GuidedView; page: GuidedRequest; fresh: boolean; changed: boolean }) {
  const online = useOnline();
  const said = useSaid(view.card.task);
  const { busy, problem, send, forget } = useSend();
  const [open, setOpen] = useState<'form' | null>(null);
  const [kind, setKind] = useState<GuidedButton['kind']>('redo');
  // The note typed stays when the sheet is closed, or the connection cut.
  const note = draft(`review-note:${id}:${page.point}`);
  const task = view.card.task;
  const off = !online || !fresh || busy || view.held !== null;

  const onward = () => {
    if (page.next === null) return backToSummary(id);
    go(reviewHref(id, page.next), true);
  };

  const judge = (good: boolean, written: Written | null, key: string) =>
    api.judgePoint(task, page.point, {
      key,
      good,
      note: written?.text ?? null,
      keep: written?.keep ?? null,
      images: written?.images ?? [],
      seen: shownOf(id).seen,
      request: id,
    });

  const take = async (button: GuidedButton) => {
    forget();
    if (button.kind === 'redo' || button.kind === 'complete') {
      setKind(button.kind);
      return setOpen('form');
    }
    const went = await send({ gesture: button.kind, point: page.point, seen: shownOf(id).seen }, async (key) => {
      const done = button.kind === 'good' ? await judge(true, null, key) : await api.actPoint(task, page.point, { key, gesture: button.kind, request: id });
      sayDone(task, done);
    });
    if (went && button.kind === 'good') onward();
  };

  const written = async (given: Written) => {
    const went = await send(
      { judge: given, point: page.point, seen: shownOf(id).seen },
      async (key) => sayDone(task, await judge(false, given, key)),
      true,
    );
    if (!went) return;
    note.set({ ...note.get(), text: '', images: [] });
    setOpen(null);
    onward();
  };

  return (
    <>
      <div className="stacked">
        <Progress page={page} />
        <Words id={id} page={page} />
      </div>
      <Foot>
        {said}
        {view.held ? (
          <Notice tone="danger" icon="clock">
            {view.held}
          </Notice>
        ) : null}
        {changed ? <CodeMoved id={id} /> : null}
        {problem && !open ? (
          <Notice tone="danger" icon="triangle-alert">
            {problem}
          </Notice>
        ) : null}
        <div className="buttons rv-foot">
          {/* The dark one last, at the right, under the thumb. */}
          {[...page.buttons].sort((a, b) => Number(a.dark) - Number(b.dark)).map((button) => (
            <Button key={button.kind} tone={button.dark ? 'primary' : 'secondary'} disabled={off} onClick={() => void take(button)}>
              {button.kind === 'good' ? <Icon name="check" size={16} /> : null}
              {button.label}
            </Button>
          ))}
        </div>
      </Foot>
      {open && page.form ? (
        <FormSheet form={page.form} add keepIn={note} key={kind} busy={busy} problem={problem} done={(given) => void written(given)} onClose={() => setOpen(null)} />
      ) : null}
    </>
  );
}

function Menu({ id, view, page }: { id: string; view: GuidedView; page: GuidedRequest }) {
  const { t } = useWords();
  const online = useOnline();
  const title = useId();
  const [shown, setShown] = useState(false);
  const { busy, problem, send } = useSend();
  const [form, setForm] = useState(false);
  const note = draft(`review-note:${id}:${page.point}`);
  const task = view.card.task;
  const run = async (button: GuidedButton) => {
    if (button.kind === 'redo' || button.kind === 'complete') return setForm(true);
    const went = await send({ gesture: button.kind, point: page.point }, async (key) =>
      sayDone(task, await api.actPoint(task, page.point, { key, gesture: button.kind, request: id })),
    );
    if (went) setShown(false);
  };
  if (page.menu.length === 0) return null;
  return (
    <>
      <IconButton icon="ellipsis" label={t('review.more')} onClick={() => setShown(true)} />
      {shown && !form ? (
        <Sheet labelledBy={title} onClose={() => setShown(false)}>
          <div className="writing-head">
            <h2 id={title}>{page.name}</h2>
            <IconButton icon="x" label={t('common.close')} onClick={() => setShown(false)} data-first />
          </div>
          {problem ? (
            <Notice tone="danger" icon="triangle-alert">
              {problem}
            </Notice>
          ) : null}
          <div className="pt-choices">
            {page.menu.map((button) => (
              <button type="button" key={button.kind} disabled={!online || busy} onClick={() => void run(button)}>
                <strong>{button.label}</strong>
              </button>
            ))}
          </div>
        </Sheet>
      ) : null}
      {form && page.form ? (
        <FormSheet
          form={page.form}
          add
          keepIn={note}
          busy={busy}
          problem={problem}
          done={async (given) => {
            const went = await send(
              { judge: given, point: page.point },
              async (key) =>
                sayDone(task, await api.judgePoint(task, page.point, { key, good: false, note: given.text, keep: given.keep, images: given.images, seen: shownOf(id).seen, request: id })),
              true,
            );
            if (!went) return;
            note.set({ ...note.get(), text: '', images: [] });
            setForm(false);
            setShown(false);
          }}
          onClose={() => setForm(false)}
        />
      ) : null}
    </>
  );
}

export function ReviewPoint({ id, point }: { id: string; point: number }) {
  const { t } = useWords();
  const review = useReview(id);
  const view = review.data;
  const page = view?.pages.find((one) => one.point === point);

  useEffect(() => {
    document.querySelector('[data-scroll]')?.scrollTo?.(0, 0);
  }, [point]);

  return (
    <Screen
      className="request review"
      header={
        <header className="rv-bar">
          <IconButton icon="chevron-left" label={t('common.back')} onClick={() => backToSummary(id)} />
          <Title>{t('review.title')}</Title>
          {page?.progress ? <span className="meta">{page.progress.text}</span> : null}
          {view && page ? <Menu id={id} view={view} page={page} /> : null}
        </header>
      }
    >
      {view && page ? (
        <Page id={id} view={view} page={page} fresh={review.fresh} changed={review.changed} />
      ) : (
        <Reviewed review={review}>
          {() => (
            <a className="row-card" href={href('requests', id)}>
              <span className="grow">{t('review.title')}</span>
              <Icon name="chevron-right" size={18} />
            </a>
          )}
        </Reviewed>
      )}
    </Screen>
  );
}
