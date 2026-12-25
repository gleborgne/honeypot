// One point: what was asked, its rounds with their answer and proof, and the gestures.

import { useId, useState, type ReactNode } from 'react';
import { api } from '../api/client';
import type { PointGestureKind } from '../api/types/PointGestureKind';
import type { PointGestureView } from '../api/types/PointGestureView';
import type { PointPageView } from '../api/types/PointPageView';
import type { PointRoundView } from '../api/types/PointRoundView';
import { useWords } from '../i18n/strings';
import { holdDeletion, sayDone } from '../state/points-done';
import { useResource, type Resource } from '../state/resource';
import { go, href } from '../state/router';
import { Button, IconButton, Notice } from '../ui/controls';
import { Icon } from '../ui/icons';
import { Loaded, Screen, useOnline } from '../ui/layout';
import { Markdown } from '../ui/markdown';
import { Shots } from '../ui/point-photos';
import { Sheet } from '../ui/sheet';
import { FormSheet, useSaid, useSend, type Written } from './points-parts';
import { Head } from './reading';

function Round({ round, past }: { round: PointRoundView; past: boolean }) {
  const { answer, opinion } = round;
  return (
    <div className="pt-part">
      <dt>{round.title}</dt>
      {round.sent ? <dd className="meta">{round.sent}</dd> : null}
      {answer ? (
        <dd className={past ? 'subtle' : undefined}>
          <span className="pt-head">{answer.head}</span>
          <Markdown text={answer.text} />
          <Shots list={answer.pictures} />
          {answer.proof ? (
            <div className="pt-proof">
              <Icon name="circle-check" size={14} />
              <div className="grow">
                <span className="meta">{answer.proof.title}</span>
                <Markdown text={answer.proof.text} />
                <Shots list={answer.proof.pictures} />
              </div>
            </div>
          ) : null}
          {answer.checked ? <span className="meta">{answer.checked}</span> : null}
        </dd>
      ) : null}
      {round.waiting ? <dd className="subtle">{round.waiting}</dd> : null}
      {opinion ? (
        <dd>
          {opinion.text}
          {opinion.note ? <Markdown text={opinion.note} /> : null}
          <Shots list={opinion.pictures} />
        </dd>
      ) : null}
    </div>
  );
}

function Body({ view }: { view: PointPageView }) {
  const place = view.place;
  const where = place ? (
    <>
      <Icon name="file-text" size={14} />
      {place.text}
    </>
  ) : null;
  return (
    <>
      <div className="stack">
        <h2 className="pt-title">{view.title}</h2>
        <span className="meta">{view.task}</span>
        {view.state === view.asked ? null : <span className="meta">{view.state}</span>}
      </div>
      <dl className="pt-story">
        <div className="pt-part">
          <dt>
            {view.asked} · {view.asked_at}
          </dt>
          {/* A request of one line is said by the title already. */}
          {view.text.trim() === view.title || view.text === '' ? null : (
            <dd>
              <Markdown text={view.text} />
            </dd>
          )}
          {view.pictures.length > 0 ? (
            <dd>
              <Shots list={view.pictures} />
            </dd>
          ) : null}
          {place ? (
            <dd>
              {place.href ? (
                <a className="meta pt-place" href={place.href}>
                  {where}
                </a>
              ) : (
                <span className="meta pt-place">{where}</span>
              )}
              {place.excerpt ? <blockquote className={place.code ? 'writing-about pt-code' : 'writing-about'}>{place.excerpt}</blockquote> : null}
            </dd>
          ) : null}
        </div>
        {view.rounds.map((round, index) => (
          <Round key={round.title} round={round} past={index < view.rounds.length - 1} />
        ))}
      </dl>
      {view.leaves ? <p className="meta">{view.leaves}</p> : null}
      {view.ended ? <p className="meta">{view.ended}</p> : null}
      {view.moved_to ? (
        <a className="row-card" href={href('tasks', view.moved_to.id)}>
          <span className="grow">{view.moved_to.label}</span>
          <Icon name="chevron-right" size={18} />
        </a>
      ) : null}
    </>
  );
}

type Open = { sheet: 'menu' } | { sheet: 'redo'; kind: PointGestureKind } | { sheet: 'edit' } | null;

/** The page of a point; `run` does a gesture that needs no words. */
function Page({ task, point, run, redo, edit }: {
  task: string;
  point: Resource<PointPageView>;
  run: (view: PointPageView, gesture: PointGestureKind, key: string) => Promise<void>;
  redo: (written: Written, key: string) => Promise<void>;
  edit: (written: Written) => Promise<void>;
}) {
  const { t } = useWords();
  const online = useOnline();
  const title = useId();
  const [open, setOpen] = useState<Open>(null);
  const { busy, problem, send, forget } = useSend();
  const said = useSaid(task);
  const view = point.data;
  // Nothing is judged from what is not up to date.
  const off = !online || busy || !point.fresh;
  const close = () => {
    setOpen(null);
    forget();
  };
  const take = (gesture: PointGestureView) => {
    if (!view) return;
    forget();
    if (gesture.kind === 'redo' || gesture.kind === 'complete') return setOpen({ sheet: 'redo', kind: gesture.kind });
    if (gesture.kind === 'edit') return setOpen({ sheet: 'edit' });
    setOpen(null);
    void send({ gesture: gesture.kind }, (key) => run(view, gesture.kind, key));
  };
  const written = (what: unknown, act: (key: string) => Promise<void>) =>
    void send(what, act, true).then((done) => done && setOpen(null));

  // As drawn: what settles the point is on the right, under the thumb.
  const main = [...(view?.main ?? [])].sort((a, b) => Number(a.kind === 'good') - Number(b.kind === 'good'));
  let foot: ReactNode = null;
  if (view && (view.main.length > 0 || said || (problem && !open))) {
    foot = (
      <div className="foot">
        {said}
        {problem && !open ? (
          <Notice tone="danger" icon="triangle-alert">
            {problem}
          </Notice>
        ) : null}
        {main.length > 0 ? (
          <div className="pt-main">
            {main.map((gesture) => (
              <Button key={gesture.kind} tone={gesture.kind === 'good' ? 'primary' : 'secondary'} disabled={off} onClick={() => take(gesture)}>
                {gesture.kind === 'good' ? <Icon name="check" size={16} /> : null}
                {gesture.label}
              </Button>
            ))}
          </div>
        ) : null}
      </div>
    );
  }
  return (
    <Screen className="points"
      header={
        <Head title={view?.name ?? ''} home={href('tasks', task, 'points')}>
          {view && view.menu.length > 0 ? (
            <IconButton icon="ellipsis" label={view.menu_label} onClick={() => setOpen({ sheet: 'menu' })} />
          ) : null}
        </Head>
      }
      foot={foot}
    >
      <Loaded resource={point}>{(one) => <Body view={one} />}</Loaded>
      {view && open?.sheet === 'menu' ? (
        <Sheet labelledBy={title} onClose={close}>
          <div className="writing-head">
            <h2 id={title}>{view.name}</h2>
            <IconButton icon="x" label={t('common.close')} onClick={close} data-first />
          </div>
          <div className="pt-choices">
            {view.menu.map((gesture) => (
              <button type="button" key={gesture.kind} disabled={off} onClick={() => take(gesture)}>
                <strong>{gesture.label}</strong>
                {gesture.hint ? <span className="meta">{gesture.hint}</span> : null}
              </button>
            ))}
          </div>
        </Sheet>
      ) : null}
      {view?.redo && open?.sheet === 'redo' ? (
        <FormSheet
          form={view.redo}
          add
          busy={busy}
          problem={problem}
          done={(note) => written({ redo: note }, (key) => redo(note, key))}
          onClose={close}
        />
      ) : null}
      {view?.edit && open?.sheet === 'edit' ? (
        <FormSheet form={view.edit} busy={busy} problem={problem} done={(changed) => written({ edit: changed }, () => edit(changed))} onClose={close} />
      ) : null}
    </Screen>
  );
}

export function Point({ id, point }: { id: string; point: number }) {
  const read = useResource(`point:${id}:${point}`, () => api.point(id, point));
  const judge = async (good: boolean, note: Written | null, key: string) => {
    const text = note?.text.trim() ?? '';
    const body = { key, good, note: text === '' ? null : text, keep: note?.keep ?? null, images: note?.images ?? [], seen: null };
    sayDone(id, await api.judgePoint(id, point, body));
  };
  return (
    <Page
      task={id}
      point={read}
      run={async (_, gesture, key) => {
        if (gesture === 'good') return judge(true, null, key);
        const done = await api.actPoint(id, point, { key, gesture });
        sayDone(id, done);
        // A deleted point has no page left.
        if (gesture === 'delete') go(href('tasks', id, 'points'), true);
      }}
      redo={(note, key) => judge(false, note, key)}
      edit={(changed) => api.editPoint(id, point, { text: changed.text, keep: changed.keep })}
    />
  );
}

export function PrivatePoint({ id, point }: { id: string; point: string }) {
  const read = useResource(`private-point:${id}:${point}`, () => api.privatePoint(id, point));
  const list = href('tasks', id, 'points');
  return (
    <Page
      task={id}
      point={read}
      run={async (view, gesture, key) => {
        if (gesture === 'share') {
          sayDone(id, await api.sharePoint(id, point, key));
          go(list, true);
        } else if (gesture === 'delete' && view.delete_held) {
          holdDeletion(id, point, view.delete_held);
          go(list, true);
        }
      }}
      redo={async () => {}}
      edit={(changed) => api.editPrivatePoint(id, point, { text: changed.text, keep: changed.keep })}
    />
  );
}
