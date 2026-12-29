// The review of a task by an agent: asked, running, failed, and its remarks, each with what the
// human makes of it. Every word comes from the PC, the counts of the buttons included.

import { useEffect, useId, useState, type ReactNode } from 'react';
import { api } from '../api/client';
import { ApiError } from '../api/http';
import type { AgentReviewView } from '../api/types/AgentReviewView';
import type { DecideView } from '../api/types/DecideView';
import type { RemarkGesture } from '../api/types/RemarkGesture';
import type { RemarkView } from '../api/types/RemarkView';
import type { ReviewFormView } from '../api/types/ReviewFormView';
import type { ReviewOpinionView } from '../api/types/ReviewOpinionView';
import { useWords } from '../i18n/strings';
import { draft, edit } from '../state/draft';
import { useKeptFocus } from '../state/kept-focus';
import { ticksOf } from '../state/remark-ticks';
import { useResource } from '../state/resource';
import { go, href } from '../state/router';
import { useStore } from '../state/store';
import { Button, ButtonLink, Empty, IconButton, Notice } from '../ui/controls';
import { Icon, type IconName } from '../ui/icons';
import { Foot, Loaded, Screen } from '../ui/layout';
import { Markdown } from '../ui/markdown';
import { Sheet } from '../ui/sheet';
import { WritingSheet } from '../ui/writing';
import { Away, useActing, type Acting } from './acting';
import { reviewAgain, ReviewBar } from './agent-review-entry';
import { useSaid } from './points-parts';
import { Files, Head } from './reading';

const read = (id: string) => () => api.agentReview(id);

/** One of a few, in a sheet. */
interface Option {
  id: string;
  name: string;
  detail: string | null;
  chosen: boolean;
}

/** `several`: each one is put or taken away, and the sheet stays. */
function Pick({ title, options, pick, several = false, onClose }: { title: string; options: Option[]; pick: (id: string) => void; several?: boolean; onClose: () => void }) {
  const { t } = useWords();
  const id = useId();
  return (
    <Sheet labelledBy={id} onClose={onClose}>
      <div className="writing-head">
        <h2 id={id}>{title}</h2>
        <IconButton icon="x" label={t('common.close')} onClick={onClose} />
      </div>
      <div className="pt-choices">
        {options.map((option) => (
          <button type="button" key={option.id} className="tm-option" aria-pressed={option.chosen} data-first={option.chosen || undefined} onClick={() => pick(option.id)}>
            <span>
              <span className="tm-name">{option.name}</span>{' '}
              {option.detail ? <span className="tm-meta">{option.detail}</span> : null}
            </span>
            {option.chosen ? <Icon name="check" size={18} /> : null}
          </button>
        ))}
      </div>
      {several ? (
        <Button tone="primary" onClick={onClose}>
          {t('agent_review.agents_done')}
        </Button>
      ) : null}
    </Sheet>
  );
}

/** What is chosen: opens the others when there are some. */
function Chosen({ icon, name, detail, label, open }: { icon: IconName; name: string; detail: string | null; label: string; open: (() => void) | null }) {
  const inside = (
    <>
      <Icon name={icon} />
      <span>
        <span className="sr-only">{label}, </span>{' '}
        {name}{' '}
        {detail ? <span className="tm-meta">{detail}</span> : null}
      </span>
      {open ? <Icon name="chevron-right" /> : null}
    </>
  );
  return (
    <li>
      {open ? (
        <button type="button" className="tm-row" aria-haspopup="dialog" onClick={open}>
          {inside}
        </button>
      ) : (
        <div className="tm-row">{inside}</div>
      )}
    </li>
  );
}

function AskForm({ id, form, fresh }: { id: string; form: ReviewFormView; fresh: boolean }) {
  const acting = useActing(id, fresh);
  const [picked, setPicked] = useState<string[] | null>(null);
  const [wanted, setWanted] = useState<string | null>(null);
  const [open, setOpen] = useState<'model' | 'scope' | null>(null);
  // Stays off until the PC says the review runs: the screen then gives way to it.
  const [asked, setAsked] = useState(false);
  const store = draft(`review-ask:${id}`);
  const words = useStore(store).text;
  const field = useId();
  const usual = form.models.filter((one) => one.chosen);
  const kept = form.models.filter((one) => picked?.includes(one.id));
  const models = kept.length > 0 ? kept : usual.length > 0 ? usual : form.models.slice(0, 1);
  const full = models.length >= form.most;
  const scope = form.scopes.find((one) => one.scope === wanted) ?? form.scopes.find((one) => one.chosen) ?? form.scopes[0];
  const problem = form.problem ?? models.find((one) => one.problem)?.problem ?? null;

  const start = async () => {
    if (models.length === 0 || !scope) return;
    const body = { readers: models.map((one) => one.id), scope: scope.scope, instructions: words.trim() || null };
    const sent = await acting.act({ what: body, label: form.start, send: (key) => api.startReview(id, { key, ...body }) });
    if (sent !== null) edit(store, { text: '' });
    setAsked(sent !== null);
  };
  return (
    <Screen
      className="team"
      header={<AskHead id={id} />}
      foot={
        <Foot>
          {acting.notice}
          {problem ? (
            <Notice tone="danger" icon="triangle-alert">
              {problem}
            </Notice>
          ) : null}
          <Button tone="primary" disabled={acting.blocked || asked || problem !== null || models.length === 0 || !scope} onClick={() => void start()}>
            {form.start}
          </Button>
          <Away />
        </Foot>
      }
    >
      <p>{form.lead}</p>
      <ul className="card tm-rows">
        {models.map((model) => (
          <Chosen key={model.id} icon="bot" label={form.model_label} name={model.name} detail={model.note} open={form.models.length > 1 ? () => setOpen('model') : null} />
        ))}
        {scope ? (
          <Chosen icon="files" label={form.scope_label} name={scope.title} detail={scope.detail} open={form.scopes.length > 1 ? () => setOpen('scope') : null} />
        ) : null}
      </ul>
      <div className="stack">
        <label htmlFor={field}>{form.instructions_label}</label>
        <textarea id={field} className="field" rows={3} value={words} placeholder={form.instructions_hint} onChange={(event) => edit(store, { text: event.target.value })} />
      </div>
      {models.map((model) => (
        <p key={model.id} className="tm-meta">
          {models.length > 1 ? `${model.name} · ${model.cost}` : model.cost}
        </p>
      ))}
      {models.length === 1 && models[0]?.fallback ? <p className="tm-meta">{models[0].fallback}</p> : null}
      {open === 'model' ? (
        <Pick
          title={form.model_label}
          options={form.models.map((one) => ({ id: one.id, name: one.name, detail: one.problem ?? one.note, chosen: models.includes(one) }))}
          several
          pick={(next) => {
            const now = models.map((one) => one.id);
            if (now.includes(next)) setPicked(now.length > 1 ? now.filter((one) => one !== next) : now);
            else if (!full) setPicked([...now, next]);
          }}
          onClose={() => setOpen(null)}
        />
      ) : null}
      {open === 'scope' ? (
        <Pick
          title={form.scope_label}
          options={form.scopes.map((one) => ({ id: one.scope, name: one.title, detail: one.detail, chosen: one === scope }))}
          pick={(next) => {
            setWanted(next);
            setOpen(null);
          }}
          onClose={() => setOpen(null)}
        />
      ) : null}
      {acting.sheet}
    </Screen>
  );
}

function AskHead({ id }: { id: string }) {
  const { t } = useWords();
  return <Head title={t('agent_review.ask')} home={href('tasks', id)} />;
}

export function AskReview({ id }: { id: string }) {
  const { t } = useWords();
  const review = useResource(`agent-review:${id}`, read(id));
  const view = review.data;
  // Asked from here or from the PC: the review takes the place of its form.
  const over = review.fresh && view !== undefined && view.form === null && (view.running !== null || view.failed !== null || view.opinion !== null);
  useEffect(() => {
    if (over) go(href('tasks', id, 'review'), true);
  }, [over, id]);
  if (view?.form) return <AskForm id={id} form={view.form} fresh={review.fresh} />;
  return (
    <Screen className="team" header={<AskHead id={id} />}>
      <Loaded resource={review}>{() => (over ? null : <Empty title={t('agent_review.none')} />)}</Loaded>
    </Screen>
  );
}

/** The box, when it is still to decide; then what became of it. */
function Remark({ task, remark, on, set }: { task: string; remark: RemarkView; on: boolean; set: (on: boolean) => void }) {
  const box = useId();
  const { became } = remark;
  return (
    <li className="tm-row tm-remark">
      {became ? (
        <span className="gl-wait">
          <Icon name="check" size={18} />
        </span>
      ) : (
        <span className="pt-box">
          <input id={box} type="checkbox" aria-label={remark.label} checked={on} onChange={(event) => set(event.target.checked)} />
          <span aria-hidden="true">{on ? <Icon name="check" size={14} /> : null}</span>
        </span>
      )}
      <h2 className="tm-name">{became ? remark.title : <label htmlFor={box}>{remark.title}</label>}</h2>
      <span className={`tm-chip tm-${remark.severity}`}>{remark.severity_word}</span>
      <div className="tm-second">
        {remark.by ? <p className="tm-meta">{remark.by}</p> : null}
        {remark.text ? <p className="tm-meta">{remark.text}</p> : null}
        {remark.place ? (
          remark.opens ? (
            <a className="tm-place" href={href('tasks', task, 'review', 'code', String(remark.id))}>
              <Icon name="file-code" size={14} />
              <span>{remark.place}</span>
            </a>
          ) : (
            <p className="tm-meta">{remark.place}</p>
          )
        ) : null}
        {remark.unplaced ? <p className="tm-meta">{remark.unplaced}</p> : null}
        {became ? (
          became.point === null ? (
            <p className="tm-became">{became.text}</p>
          ) : (
            <a className="tm-place" href={href('tasks', task, 'points', String(became.point))}>
              <Icon name="list-checks" size={14} />
              <span>{became.text}</span>
            </a>
          )
        ) : null}
      </div>
    </li>
  );
}

function Decide({ task, opinion, decide, ticked, request, acting }: {
  task: string;
  opinion: ReviewOpinionView;
  decide: DecideView;
  ticked: RemarkView[];
  request: string | null;
  acting: Acting;
}) {
  const { t } = useWords();
  const store = draft(`dismiss:${opinion.review}`);
  const why = useStore(store).text;
  const [open, setOpen] = useState<'other' | 'dismiss' | null>(null);
  const title = useId();
  const count = ticked.length;
  const remarks = ticked.map((remark) => remark.id);
  const stays = opinion.remarks.filter((remark) => !remark.became && !remarks.includes(remark.id));
  // The one that stays is named by its place.
  const alone = count > 0 && stays.length === 1 ? decide.stays.find((one) => one.remark === stays[0]?.id)?.text : undefined;
  const fix = decide.fix[count] ?? '';

  const send = (action: RemarkGesture, label: string, reason: string | null = null) =>
    acting.act({
      what: [action, remarks, reason],
      label,
      confirm: action === 'fix' ? decide.confirm : null,
      send: (key, confirmed) => api.decideRemarks(task, { key, review: opinion.review, remarks, action, reason, confirmed }),
    });
  const dismiss = async () => {
    if (!(await send('dismiss', decide.dismiss, why.trim() || null))) return;
    edit(store, { text: '' });
    setOpen(null);
  };
  return (
    <>
      <p className="tm-meta" aria-live="polite">
        {[decide.hints[count], alone].filter(Boolean).join(' ')}
      </p>
      <div className="pt-send">
        {count === 0 && request ? (
          <ButtonLink tone="primary" to={href('requests', request)}>
            {t('agent_review.human')}
          </ButtonLink>
        ) : (
          <Button tone="primary" className="grow" disabled={acting.blocked || count === 0} onClick={() => void send('fix', fix)}>
            <Icon name={acting.busy ? 'loader-circle' : 'send'} size={18} />
            {fix}
          </Button>
        )}
        <button type="button" className="pt-other" aria-label={t('agent_review.other')} title={t('agent_review.other')} aria-haspopup="dialog" disabled={acting.blocked || count === 0} onClick={() => setOpen('other')}>
          <Icon name="ellipsis" />
        </button>
      </div>
      {open === 'other' ? (
        <Sheet labelledBy={title} onClose={() => setOpen(null)}>
          <div className="writing-head">
            <h2 id={title}>{t('agent_review.other')}</h2>
            <IconButton icon="x" label={t('common.close')} onClick={() => setOpen(null)} />
          </div>
          <div className="pt-choices">
            <button
              type="button"
              data-first
              onClick={() => {
                setOpen(null);
                void send('keep', decide.keep);
              }}
            >
              {decide.keep}
            </button>
            <button
              type="button"
              onClick={() => {
                acting.forget();
                setOpen('dismiss');
              }}
            >
              {decide.dismiss}
            </button>
          </div>
        </Sheet>
      ) : null}
      {open === 'dismiss' ? (
        <WritingSheet
          title={decide.dismiss_titles[count] ?? decide.dismiss}
          about={ticked.map((remark) => remark.title).join('\n')}
          placeholder={decide.why}
          send={decide.dismiss}
          text={why}
          edit={(text) => edit(store, { text })}
          optional
          busy={acting.busy}
          blocked={acting.blocked || count === 0}
          problem={acting.problem}
          done={() => void dismiss()}
          onClose={() => setOpen(null)}
        />
      ) : null}
    </>
  );
}

/** The words of the review, its remarks, and the buttons under them. */
function Opinion({ view, opinion, fresh, header }: { view: AgentReviewView; opinion: ReviewOpinionView; fresh: boolean; header: ReactNode }) {
  const { t } = useWords();
  const acting = useActing(view.task, fresh);
  const said = useSaid(view.task);
  const store = ticksOf(opinion.review);
  const moved = useStore(store);
  const isOn = (remark: RemarkView) => !remark.became && (moved[remark.id] ?? remark.ticked);
  const { decide } = opinion;
  const asks = view.form !== null && view.ask !== null;
  return (
    <Screen
      className="team"
      header={header}
      foot={
        decide || view.request || said || acting.notice ? (
          <Foot>
            {acting.notice}
            {said}
            {decide ? (
              <Decide task={view.task} opinion={opinion} decide={decide} ticked={opinion.remarks.filter(isOn)} request={view.request} acting={acting} />
            ) : view.request ? (
              <ButtonLink tone="primary" to={href('requests', view.request)}>
                {t('agent_review.human')}
              </ButtonLink>
            ) : null}
            <Away />
          </Foot>
        ) : null
      }
    >
      {opinion.before ? <p className="notice notice-muted">{opinion.before}</p> : null}
      {opinion.summary ? <Markdown text={opinion.summary} /> : null}
      {opinion.remarks.length > 0 ? (
        <ul className="card tm-rows">
          {opinion.remarks.map((remark) => (
            <Remark key={remark.id} task={view.task} remark={remark} on={isOn(remark)} set={(on) => store.set({ ...store.get(), [remark.id]: on })} />
          ))}
        </ul>
      ) : null}
      <p className="tm-meta">{opinion.by}</p>
      {opinion.fallback ? <p className="tm-meta">{opinion.fallback}</p> : null}
      {asks && view.ask ? <ButtonLink to={href('tasks', view.task, 'review', 'ask')}>{view.ask.label}</ButtonLink> : null}
      {acting.sheet}
    </Screen>
  );
}

/** It runs, it failed, or there is none. */
function Without({ view, fresh, header }: { view: AgentReviewView; fresh: boolean; header: ReactNode }) {
  const { t } = useWords();
  const acting = useActing(view.task, fresh);
  const said = useSaid(view.task);
  const { running, failed, ask, request } = view;
  return (
    <Screen
      className="team"
      header={header}
      foot={
        <Foot>
          {acting.notice}
          {said}
          {request ? (
            // Reading it oneself is not held by a review that runs.
            <ButtonLink tone={running ? 'secondary' : 'primary'} to={href('requests', request)}>
              {t('agent_review.human')}
            </ButtonLink>
          ) : null}
          {ask?.again ? (
            <Button disabled={acting.blocked || ask.problem !== null} onClick={() => reviewAgain(acting, view.task, ask)}>
              {ask.label}
            </Button>
          ) : null}
          {view.form && ask ? <ButtonLink to={href('tasks', view.task, 'review', 'ask')}>{ask.label}</ButtonLink> : null}
          {!request && !ask ? <ButtonLink to={href('tasks', view.task)}>{t('new.open')}</ButtonLink> : null}
          <Away />
        </Foot>
      }
    >
      {running ? (
        <>
          <ReviewBar task={view.task} running={running.bar} acting={acting} open={false} />
          <p>{running.text}</p>
          {running.readers.map((line) => (
            <p key={line} className="tm-meta">
              {line}
            </p>
          ))}
          {running.fallback ? <p className="tm-meta">{running.fallback}</p> : null}
        </>
      ) : failed ? (
        <section className="card tm-line">
          <span className="gl-alert">
            <Icon name="circle-x" size={18} />
          </span>
          <p className="grow">{failed}</p>
        </section>
      ) : (
        <Empty title={t('agent_review.none')} />
      )}
      {ask?.problem ? <p className="tm-meta">{ask.problem}</p> : null}
      {acting.sheet}
    </Screen>
  );
}

export function AgentReview({ id }: { id: string }) {
  const { t } = useWords();
  useKeptFocus();
  const review = useResource(`agent-review:${id}`, read(id));
  const view = review.data;
  const header = (
    <Head title={t('agent_review.title')} home={href('tasks', id)}>
      {view?.opinion?.time ? <span className="tm-meta">{view.opinion.time}</span> : undefined}
    </Head>
  );
  if (!view) {
    return (
      <Screen className="team" header={header}>
        <Loaded resource={review}>{() => null}</Loaded>
      </Screen>
    );
  }
  return view.opinion ? (
    <Opinion key={view.opinion.review} view={view} opinion={view.opinion} fresh={review.fresh} header={header} />
  ) : (
    <Without view={view} fresh={review.fresh} header={header} />
  );
}

/** The code a remark is about, to read only. */
export function RemarkCode({ id, remark }: { id: string; remark: string }) {
  const { t } = useWords();
  const code = useResource(`remark-code:${id}/${remark}`, () => api.remarkCode(id, remark));
  const gone = code.error instanceof ApiError ? code.error.message : null;
  return (
    <Screen className="team" header={<Head title={t('agent_review.code')} home={href('tasks', id, 'review')} />}>
      {gone ? (
        // The code went on without this place: nothing to try again.
        <Notice tone="muted" icon="file-code">
          {gone}
        </Notice>
      ) : (
        <Loaded resource={code}>
          {(view) => (
            <>
              <div>
                <h2 className="tm-name">{view.title}</h2>
                <p className="tm-meta">{view.place}</p>
              </div>
              <Files view={view.diff} at={view.at} />
            </>
          )}
        </Loaded>
      )}
    </Screen>
  );
}
