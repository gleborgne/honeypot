// What starts by itself in a project: the tasks that come back, those planned once, and the work
// that waits for credit.

import { useState } from 'react';
import { api } from '../api/client';
import type { RepeatFields } from '../api/types/RepeatFields';
import type { RepeatLine } from '../api/types/RepeatLine';
import type { RunnerChoice } from '../api/types/RunnerChoice';
import { useWords } from '../i18n/strings';
import { lastChoice, lastOr, lastRunner } from '../state/last-choice';
import { useResource } from '../state/resource';
import { go, href } from '../state/router';
import { useStore } from '../state/store';
import { Button, IconButton, IconLink } from '../ui/controls';
import { GroupTitle } from '../ui/glance';
import { Icon } from '../ui/icons';
import { Foot, Loaded, Screen, Title } from '../ui/layout';
import { Line, Lines } from '../ui/lines';
import { MenuSheet } from '../ui/menu';
import { useProjectChange } from './project-change';
import { appear } from '../state/appear';

export function Planned({ id }: { id: string }) {
  const { t } = useWords();
  const planned = useResource(`planned:${id}`, () => api.projectPlanned(id));
  const { change, disabled, sheet } = useProjectChange(id);
  const [menu, setMenu] = useState<RepeatLine | null>(null);
  const leave = (act: () => void) => () => {
    setMenu(null);
    act();
  };
  return (
    <Loaded resource={planned}>
      {(page) => (
        <div className="gl-list">
          <GroupTitle title={t('projects.repeats')}>
            <IconLink icon="plus" label={t('projects.new_repeat')} to={href('projects', id, 'planned', 'new')} />
          </GroupTitle>
          {page.repeats.length === 0 ? <p className="subtle">{t('projects.repeats_none')}</p> : null}
          {page.repeats.map((repeat) => (
            <section key={repeat.id} className="card gl-card">
              <div className="gl-head">
                <h3 className="gl-title lb-whole">{repeat.fields.title}</h3>
                <IconButton
                  icon="ellipsis"
                  label={t('projects.repeat_actions', { title: repeat.fields.title })}
                  aria-haspopup="dialog"
                  disabled={disabled}
                  onClick={() => setMenu(repeat)}
                />
              </div>
              <span>{repeat.when}</span>
              {repeat.last ? (
                repeat.last_task ? (
                  <a className="gl-link lb-link" href={href('tasks', repeat.last_task)}>
                    {repeat.last}
                  </a>
                ) : (
                  <span className="gl-small">{repeat.last}</span>
                )
              ) : null}
              {repeat.trouble ? <span className={`gl-small${repeat.broken ? ' gl-alert' : ''}`}>{repeat.trouble}</span> : null}
              {repeat.paused ? (
                <Button disabled={disabled} onClick={() => void change({ what: 'pause_repeat', id: repeat.id, paused: false })}>
                  {t('projects.resume')}
                </Button>
              ) : null}
            </section>
          ))}
          <p className="gl-small">{t('projects.repeats_help')}</p>
          <GroupTitle title={t('projects.once')} />
          {page.once.length === 0 ? (
            <p className="subtle">{t('projects.once_none')}</p>
          ) : (
            <Lines>
              {page.once.map((once) => (
                <Line key={once.task} to={href('tasks', once.task ?? '', 'plan')} icon="clock" tone="muted" name={once.title} say={once.when} />
              ))}
            </Lines>
          )}
          <fieldset className="options">
            <legend>{t('projects.quota')}</legend>
            <label>
              <input
                type="checkbox"
                checked={page.resume_on_reset}
                disabled={disabled}
                onChange={() => void change({ what: 'resume_on_reset', on: !page.resume_on_reset })}
              />
              <span className="stack">
                {t('projects.quota_resume')}
                <small className="subtle">{t('projects.quota_help')}</small>
              </span>
            </label>
          </fieldset>
          {menu ? (
            <MenuSheet
              title={menu.fields.title}
              detail={menu.when}
              groups={[
                [
                  {
                    icon: 'play',
                    label: t('projects.start_repeat'),
                    act: leave(() => {
                      void change({ what: 'start_repeat', id: menu.id }, { runner: { name: menu.fields.title, confirm: null } }).then(
                        (done) => done?.task && !done.warning && go(href('tasks', done.task)),
                      );
                    }),
                  },
                  !menu.paused && { icon: 'pause', label: t('projects.pause'), act: leave(() => void change({ what: 'pause_repeat', id: menu.id, paused: true })) },
                  { icon: 'pencil', label: t('projects.edit'), more: true, act: leave(() => go(href('projects', id, 'planned', menu.id))) },
                ],
                [
                  {
                    icon: 'trash-2',
                    label: t('projects.remove'),
                    danger: true,
                    act: leave(() => {
                      void change(
                        { what: 'remove_repeat', id: menu.id },
                        {
                          first: {
                            title: t('projects.remove_repeat_title'),
                            text: t('projects.remove_repeat_text'),
                            command: menu.fields.title,
                            safe: t('common.cancel'),
                            button: t('projects.remove'),
                          },
                        },
                      );
                    }),
                  },
                ],
              ]}
              onClose={() => setMenu(null)}
            />
          ) : null}
          {sheet}
        </div>
      )}
    </Loaded>
  );
}

const NEW: RepeatFields = { title: '', description: '', runner: '', every: 'week', day: 1, time: '09:00' };
const EVERY = ['day', 'weekday', 'week', 'month'] as const;
const count = (n: number) => Array.from({ length: n }, (_, index) => index + 1);

/** `repeat` null: a new one. */
export function Repeat({ id, repeat }: { id: string; repeat: string | null }) {
  const { t } = useWords();
  const planned = useResource(`planned:${id}`, () => api.projectPlanned(id));
  const choices = useResource('new-task', api.newTaskChoices);
  const back = href('projects', id, 'planned');
  const known = repeat === null ? NEW : planned.data?.repeats.find((other) => other.id === repeat)?.fields;
  const runners = choices.data?.projects.find((other) => other.id === id)?.runners;
  const title = t(repeat === null ? 'projects.new_repeat' : 'projects.edit_repeat');
  if (known && runners) return <Form id={id} repeat={repeat} first={known} runners={runners} title={title} back={back} />;
  return (
    <Screen header={<Head title={title} back={back} />}>
      <Loaded resource={planned}>
        {() => <Loaded resource={choices}>{() => <p className="subtle">{t(known ? 'new.no_runner' : 'projects.repeat_gone')}</p>}</Loaded>}
      </Loaded>
    </Screen>
  );
}

function Head({ title, back }: { title: string; back: string }) {
  const { t } = useWords();
  return (
    <header className="page-head">
      <IconLink icon="x" label={t('common.close')} to={back} />
      <Title>{title}</Title>
      <span className="spacer" />
    </header>
  );
}

function Form({ id, repeat, first, runners, title, back }: {
  id: string;
  repeat: string | null;
  first: RepeatFields;
  runners: RunnerChoice[];
  title: string;
  back: string;
}) {
  const { t, lang } = useWords();
  const last = useStore(lastChoice);
  const { change, disabled, sheet } = useProjectChange(id);
  // What is typed starts from one reading: a later one does not take its place.
  const [fields, setFields] = useState(first);
  const set = (part: Partial<RepeatFields>) => setFields((now) => ({ ...now, ...part }));
  const who = fields.runner === '' ? lastOr(runners, lastRunner(last, 'task', id)) : runners.find((other) => other.id === fields.runner);
  const ready = !disabled && who !== undefined && fields.title.trim() !== '' && fields.time !== '';
  const save = async (runner: RunnerChoice) => {
    const done = await change(
      { what: 'save_repeat', id: repeat, fields: { ...fields, runner: runner.id }, revision: runner.revision },
      { runner, said: { text: t('projects.repeat_saved') } },
    );
    if (done) go(back, true);
  };
  // The first of January 2024 was a Monday.
  const dayName = (day: number) => new Date(2024, 0, day).toLocaleDateString(lang, { weekday: 'long' });
  return (
    <Screen
      header={<Head title={title} back={back} />}
      foot={
        <Foot>
          <Button tone="primary" disabled={!ready} onClick={() => who && void save(who)}>
            {t('common.save')}
          </Button>
        </Foot>
      }
    >
      <div className="stacked">
        <label className="labelled">
          {t('projects.repeat_name')}
          <input type="text" className="field" value={fields.title} placeholder={t('projects.repeat_name_hint')} onChange={(event) => set({ title: event.target.value })} />
        </label>
        <label className="labelled">
          {t('projects.repeat_what')}
          <textarea className="field" rows={5} value={fields.description} onChange={(event) => set({ description: event.target.value })} />
        </label>
        <div className="card selects">
          <label className="select-row">
            <span>{t('new.who')}</span>
            <select value={who?.id ?? ''} onChange={(event) => set({ runner: event.target.value })}>
              {who ? null : <option value="">—</option>}
              {runners.map((other) => (
                <option key={other.id} value={other.id}>
                  {other.name}
                </option>
              ))}
            </select>
            <Icon name="chevron-right" size={18} />
          </label>
          <label className="select-row">
            <span>{t('plan.when')}</span>
            <select value={fields.every} onChange={(event) => set({ every: event.target.value as RepeatFields['every'], day: 1 })}>
              {EVERY.map((every) => (
                <option key={every} value={every}>
                  {t(`projects.every.${every}`)}
                </option>
              ))}
            </select>
            <Icon name="chevron-right" size={18} />
          </label>
          {fields.every === 'week' || fields.every === 'month' ? (
            <label ref={appear} className="select-row">
              <span>{t('projects.repeat_day')}</span>
              <select value={fields.day} onChange={(event) => set({ day: Number(event.target.value) })}>
                {count(fields.every === 'week' ? 7 : 31).map((day) => (
                  <option key={day} value={day}>
                    {fields.every === 'week' ? dayName(day) : day}
                  </option>
                ))}
              </select>
              <Icon name="chevron-right" size={18} />
            </label>
          ) : null}
        </div>
        <label className="labelled">
          {t('projects.repeat_time')}
          <input type="time" className="field" value={fields.time} onChange={(event) => set({ time: event.target.value })} />
        </label>
        <p className="gl-small">{t('projects.repeats_help')}</p>
      </div>
      {sheet}
    </Screen>
  );
}
