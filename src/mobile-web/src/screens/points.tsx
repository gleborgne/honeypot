// The "Points" tab of a task, by group: note one, tick those that leave, send them.

import { useState, type ReactNode } from 'react';
import { api } from '../api/client';
import type { ClosedPointsView } from '../api/types/ClosedPointsView';
import type { PointRowView } from '../api/types/PointRowView';
import type { PointsView } from '../api/types/PointsView';
import { useWords } from '../i18n/strings';
import { held, sayDone } from '../state/points-done';
import { useResource } from '../state/resource';
import { useStore } from '../state/store';
import { Button, Empty, Notice } from '../ui/controls';
import { GroupTitle } from '../ui/glance';
import { Icon } from '../ui/icons';
import { Loaded, Screen } from '../ui/layout';
import { failure } from './failure';
import { NewPoint } from './points-new';
import { PointCard, PointRow, useSaid, useSend } from './points-parts';
import { SendBand } from './points-send';
import { appear, reveal } from '../state/appear';

/** The handled ones, folded. */
function Closed({ task, closed }: { task: string; closed: ClosedPointsView }) {
  const [open, setOpen] = useState(false);
  return (
    <section className="card pt-card">
      <button type="button" className="pt-fold" aria-expanded={open} onClick={(event) => reveal(event.currentTarget.parentElement, () => setOpen(!open))}>
        <Icon name={open ? 'chevron-down' : 'chevron-right'} size={18} />
        <span className="grow">{closed.title}</span>
        <span className="meta">{closed.detail}</span>
      </button>
      {open ? (
        <ul>
          {closed.rows.map((row) => (
            <PointRow key={row.key.id} task={task} row={row} />
          ))}
        </ul>
      ) : null}
    </section>
  );
}

function Groups({ task, view, ticked, tick, cancel }: {
  task: string;
  view: PointsView;
  ticked: ReadonlySet<number>;
  tick: (id: number, on: boolean) => void;
  cancel: (id: number) => void;
}) {
  const gone = useStore(held);
  const shown = (row: PointRowView) => row.key.kind === 'shared' || !gone.includes(row.key.id);
  return (
    <>
      {view.groups.map((group) => {
        const rows = group.rows.filter(shown);
        if (rows.length === 0) return null;
        return (
          <section className="gl-list" key={group.mark}>
            <GroupTitle title={group.title} count={rows.length}>
              {group.mark === 'private' ? <span className="meta">{group.why}</span> : null}
            </GroupTitle>
            <PointCard>
              {rows.map((row) => {
                const id = row.key.kind === 'shared' ? row.key.id : null;
                return (
                  <PointRow
                    key={row.key.id}
                    task={task}
                    row={row}
                    tick={id === null ? null : { on: ticked.has(id), set: (on) => tick(id, on) }}
                    cancel={id === null ? null : () => cancel(id)}
                  />
                );
              })}
            </PointCard>
          </section>
        );
      })}
      {view.closed ? <Closed task={task} closed={view.closed} /> : null}
      {view.empty ? <Empty title={view.empty.title} text={view.empty.what} /> : null}
    </>
  );
}

/** `foot`: what the other tabs have at the bottom; it gives its place to what leaves. */
export function Points({ id, header, foot }: { id: string; header: ReactNode; foot: ReactNode }) {
  const words = useWords();
  const { t } = words;
  const points = useResource(`points:${id}`, () => api.points(id));
  const view = points.data;
  const [ticked, setTicked] = useState<ReadonlySet<number>>(new Set());
  const [noting, setNoting] = useState(false);
  const { problem, send } = useSend();
  const said = useSaid(id);

  // What can still leave, of what was ticked.
  const boxes = new Set(
    view?.groups.flatMap((group) => group.rows.flatMap((row) => (row.tick && row.key.kind === 'shared' ? [row.key.id] : []))),
  );
  const ids = [...ticked].filter((one) => boxes.has(one)).sort((a, b) => a - b);
  const asked = ids.join('-');
  const band = useResource(`band:${id}:${asked}`, () => (asked === '' ? Promise.resolve({ band: null }) : api.pointBand(id, ids)), false);
  // The words of the band before this one stay while the new ones are read.
  const [last, setLast] = useState(band.data?.band ?? null);
  if (band.data && band.data.band !== last) setLast(band.data.band);
  const shown = asked === '' ? null : (band.data?.band ?? last);
  // Without its words nothing can leave: the reason is said, never a button that stays off.
  const unread = asked !== '' && band.error ? failure(words, band.error) : null;

  const tick = (one: number, on: boolean) => {
    const next = new Set(ticked);
    if (on) next.add(one);
    else next.delete(one);
    setTicked(next);
  };
  const cancel = (point: number) =>
    void send({ cancel: point }, async (key) => sayDone(id, await api.actPoint(id, point, { key, gesture: 'cancel_promise', request: null })));

  return (
    <Screen
      header={header}
      foot={
        shown || unread ? (
          <div ref={appear} className="foot">
            {said}
            {unread ? (
              <>
                <Notice tone="danger" icon="triangle-alert">
                  {unread}
                </Notice>
                <Button onClick={band.reload}>{t('common.retry')}</Button>
              </>
            ) : null}
            {shown ? (
              <SendBand
                task={id}
                band={shown}
                stale={!band.data || !band.fresh}
                sent={(done) => {
                  setTicked(new Set());
                  sayDone(id, done);
                }}
              />
            ) : null}
          </div>
        ) : (
          <>
            {said ? <div className="foot">{said}</div> : null}
            {foot}
          </>
        )
      }
    >
      {view?.add ? (
        <Button onClick={() => setNoting(true)}>
          <Icon name="sticky-note-plus" />
          {view.add}
        </Button>
      ) : null}
      {problem ? (
        <Notice tone="danger" icon="triangle-alert">
          {problem}
        </Notice>
      ) : null}
      <Loaded resource={points}>
        {(list) => <Groups task={id} view={list} ticked={ticked} tick={tick} cancel={cancel} />}
      </Loaded>
      {view && noting ? (
        <NewPoint
          task={id}
          words={view.note}
          noted={(done) => {
            setNoting(false);
            if (done.select !== undefined) tick(done.select, true);
            sayDone(id, done);
          }}
          onClose={() => setNoting(false)}
        />
      ) : null}
    </Screen>
  );
}
