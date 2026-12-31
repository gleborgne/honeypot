// A start for later: when, who does it, and the tasks to wait for.

import { useState } from 'react';
import { Cancelled, confirmedStart } from '../api/answer';
import { api } from '../api/client';
import type { PlanView } from '../api/types/PlanView';
import type { RunnerChoice } from '../api/types/RunnerChoice';
import { useWords } from '../i18n/strings';
import { lastChoice, lastOr, lastRunner, rememberRunner } from '../state/last-choice';
import { refresh, useResource } from '../state/resource';
import { go, href } from '../state/router';
import { useStore } from '../state/store';
import { tell } from '../state/told';
import { startSpec } from '../ui/confirm-answer';
import { Button, IconButton, IconLink, Notice } from '../ui/controls';
import { Icon } from '../ui/icons';
import { Foot, Loaded, Screen, Title, useOnline } from '../ui/layout';
import { useConfirm } from '../ui/sheet';
import { failure } from './failure';

/** As the field of the phone writes it, in its own time zone: "2026-12-02T09:00". */
export function fieldTime(at: Date): string {
  const two = (n: number) => String(n).padStart(2, '0');
  return `${at.getFullYear()}-${two(at.getMonth() + 1)}-${two(at.getDate())}T${two(at.getHours())}:${two(at.getMinutes())}`;
}

function tomorrowMorning(): Date {
  const at = new Date();
  at.setDate(at.getDate() + 1);
  at.setHours(9, 0, 0, 0);
  return at;
}

export function Plan({ id }: { id: string }) {
  const words = useWords();
  const { t } = words;
  const online = useOnline();
  const task = useResource(`task:${id}`, () => api.task(id));
  const plan = useResource(`plan:${id}`, () => api.plan(id));
  const runners = useResource(`runners:${id}`, () => api.taskRunners(id));
  const last = useStore(lastChoice);
  const { sheet, ask } = useConfirm(!online);
  const [when, setWhen] = useState<string | null>(null);
  const [runner, setRunner] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  const offered = runners.data ?? [];
  const project = task.data?.project_id ?? null;
  const who = runner === null ? lastOr(offered, lastRunner(last, 'task', project)) : offered.find((other) => other.id === runner);
  const planned = plan.data?.planned_at;
  const written = when ?? fieldTime(planned ? new Date(planned) : tomorrowMorning());
  const at = new Date(written);
  const ready = online && !busy && who !== undefined && task.data?.can_plan === true && !Number.isNaN(at.getTime());

  const run = async (act: () => Promise<void>): Promise<boolean> => {
    setBusy(true);
    setProblem(null);
    try {
      await act();
      return true;
    } catch (error) {
      if (!(error instanceof Cancelled)) setProblem(failure(words, error as Error));
      return false;
    } finally {
      setBusy(false);
      refresh();
    }
  };

  const save = async (chosen: RunnerChoice) => {
    const send = (confirmed: boolean) =>
      api.setPlan(id, { at: at.toISOString(), runner: chosen.id, revision: chosen.revision, project, confirmed });
    const done = await run(() => confirmedStart(chosen.confirm, (confirm, why) => ask(startSpec(words, confirm, why, chosen.name)), send));
    if (!done) return;
    tell({ text: t('plan.saved') });
    go(href('tasks', id), true);
  };

  return (
    <Screen
      header={
        <header className="page-head">
          <IconLink icon="x" label={t('common.close')} to={href('tasks', id)} />
          <Title>{t('plan.title')}</Title>
          <span className="spacer" />
        </header>
      }
      foot={
        <Foot>
          {problem ? (
            <Notice tone="danger" icon="triangle-alert">
              {problem}
            </Notice>
          ) : null}
          <Button tone="primary" disabled={!ready} onClick={() => who && void save(who)}>
            {t(planned ? 'plan.change' : 'plan.go')}
          </Button>
          <p className="note">{t(!online ? 'offline.no_answer' : task.data?.can_plan === false ? 'plan.not_now' : 'plan.note')}</p>
        </Foot>
      }
    >
      <Loaded resource={plan}>
        {(view) => (
          <div className="stacked">
            <p className="subtle">{view.title}</p>
            {view.planned ? (
              <div className="card select-row">
                <Icon name="clock" size={18} />
                <span className="grow">{view.planned}</span>
                <Button disabled={!online || busy} onClick={() => void run(() => api.unplan(id)).then((done) => done && tell({ text: t('plan.cancelled') }))}>
                  {t('plan.cancel')}
                </Button>
              </div>
            ) : null}
            <label className="labelled">
              {t('plan.when')}
              <input type="datetime-local" className="field" value={written} min={fieldTime(new Date())} onChange={(event) => setWhen(event.target.value)} />
            </label>
            <Loaded resource={runners}>
              {() =>
                offered.length > 0 ? (
                  <label className="select-row card">
                    <span>{t('new.who')}</span>
                    <select
                      value={who?.id ?? ''}
                      disabled={busy}
                      onChange={(event) => {
                        if (project) rememberRunner('task', project, event.target.value);
                        setRunner(event.target.value);
                      }}
                    >
                      {who ? null : <option value="">—</option>}
                      {offered.map((other) => (
                        <option key={other.id} value={other.id}>
                          {other.name}
                        </option>
                      ))}
                    </select>
                    <Icon name="chevron-right" size={18} />
                  </label>
                ) : (
                  <p className="subtle">{t('new.no_runner')}</p>
                )
              }
            </Loaded>
            <Waits view={view} disabled={!online || busy} set={(on, wait) => void run(() => api.waits(id, { on, wait }))} />
          </div>
        )}
      </Loaded>
      {sheet}
    </Screen>
  );
}

/** The tasks that must end first. Each choice is kept at once, whether a start is planned or not. */
function Waits({ view, disabled, set }: { view: PlanView; disabled: boolean; set: (task: string, wait: boolean) => void }) {
  const { t } = useWords();
  return (
    <section className="stacked" aria-label={t('plan.waits')}>
      <h2 className="gl-title">{t('plan.waits')}</h2>
      {view.waits_for.map((task) => (
        <div key={task.id} className="row-card file-row">
          <Icon name="clock" size={18} />
          <span className="grow">{task.title}</span>
          <IconButton icon="x" label={t('plan.no_wait', { title: task.title })} disabled={disabled} onClick={() => set(task.id, false)} />
        </div>
      ))}
      {view.others.length > 0 ? (
        <label className="select-row card">
          <span className="sr-only">{t('plan.add_wait')}</span>
          <select className="grow" value="" disabled={disabled} onChange={(event) => event.target.value && set(event.target.value, true)}>
            <option value="">{t('plan.add_wait')}</option>
            {view.others.map((task) => (
              <option key={task.id} value={task.id}>
                {task.project ? `${task.title} · ${task.project}` : task.title}
              </option>
            ))}
          </select>
          <Icon name="plus" size={18} />
        </label>
      ) : null}
      {view.waits_for.length > 0 && !view.planned ? <p className="gl-small">{t('plan.waits_note')}</p> : null}
    </section>
  );
}
