// A new task: what to do, pictures, project and who does it.

import { useState } from 'react';
import { confirmedStart } from '../api/answer';
import { api } from '../api/client';
import type { NewTaskBody } from '../api/types/NewTaskBody';
import { useWords } from '../i18n/strings';
import { aim, draft, edit, submit } from '../state/draft';
import { lastChoice, lastOr, lastRunner, rememberProject, rememberRunner } from '../state/last-choice';
import { refresh, useResource } from '../state/resource';
import { go, href } from '../state/router';
import { useStore } from '../state/store';
import { startSpec } from '../ui/confirm-answer';
import { Button, ButtonLink, IconLink, Notice } from '../ui/controls';
import { Icon } from '../ui/icons';
import { Foot, Loaded, Screen, Title, useOnline } from '../ui/layout';
import { PickPictures, PictureList } from '../ui/pictures';
import { useConfirm } from '../ui/sheet';
import { ReviewAtLaunch } from './agent-review-entry';
import { failure } from './failure';
import { TicketEntry } from './tickets';

/** What a creation asks for besides the words and the pictures. */
type Asked = { project: NewTaskBody['project']; start: NewTaskBody['start']; revision: NewTaskBody['revision']; confirmed: boolean; agent_review: NewTaskBody['agent_review']; ticket: NewTaskBody['ticket'] };

export function NewTask() {
  const words = useWords();
  const { t } = words;
  const online = useOnline();
  const choices = useResource('new-task', api.newTaskChoices);
  const store = draft('new-task');
  const current = useStore(store);
  const last = useStore(lastChoice);
  /** The box of the review, as the human left it for this project. */
  const [reviewed, setReviewed] = useState<{ project: string; on: boolean } | null>(null);
  const [started, setStarted] = useState<{ id: string; warning: string } | null>(null);
  const { sheet, ask } = useConfirm(!online);

  const projects = choices.data?.projects ?? [];
  // A choice that is no longer offered is made again by the person, never replaced for them.
  const { project, runner } = current.target;
  const chosen = project === null ? lastOr(projects, last.project) : projects.find((other) => other.id === project);
  const runners = chosen?.runners ?? [];
  const who = runner === null ? lastOr(runners, lastRunner(last, 'task', chosen?.id)) : runners.find((other) => other.id === runner);
  const placed = project === null || chosen !== undefined;
  const ready = online && !current.sending && current.pending === 0 && placed && current.text.trim() !== '';
  // A creation whose answer never came: it is asked again as it was, not as something else.
  const lost = current.uncertain === null ? null : (JSON.parse(current.uncertain) as Asked);

  const launch = chosen?.agent_review ?? null;
  const own = reviewed !== null && reviewed.project === chosen?.id ? reviewed.on : null;
  const review = launch === null || launch.problem !== null ? null : (own ?? launch.ticked);

  const ticket = current.ticket?.url ?? null;

  const create = async (wanted: Asked) => {
    let asked = wanted;
    aim(store, { project: asked.project, runner: asked.start ?? who?.id ?? null });
    const created = await submit(
      store,
      (key, text, images) => {
        const send = (confirmed: boolean) => {
          // A send that is tried again asks for exactly this.
          asked = { ...asked, confirmed };
          return api.createTask({ key, text, images, ...asked });
        };
        const runner = runners.find((other) => other.id === asked.start);
        if (asked.start === null || asked.confirmed) return send(asked.confirmed);
        return confirmedStart(runner?.confirm ?? null, (confirm, why) => ask(startSpec(words, confirm, why, runner?.name ?? '')), send);
      },
      (error) => failure(words, error, true),
      () => JSON.stringify(asked),
    );
    // A recipe that changed is read again, to be looked at and confirmed anew.
    if (!created) return refresh();
    const { id, warning } = created.value;
    if (warning) setStarted({ id, warning });
    else go(href('tasks', id), true);
  };

  const header = (
    <header className="page-head">
      <IconLink icon="x" label={t('common.close')} to="#/" />
      <Title>{t('new.title')}</Title>
      <span className="spacer" />
    </header>
  );

  if (started) {
    return (
      <Screen
        header={header}
        foot={
          <Foot>
            <ButtonLink tone="primary" to={href('tasks', started.id)}>
              {t('new.open')}
            </ButtonLink>
          </Foot>
        }
      >
        <Notice tone="danger" icon="triangle-alert">
          <strong>{t('new.not_started')}</strong>
          <br />
          {started.warning}
        </Notice>
      </Screen>
    );
  }

  return (
    <Screen
      header={header}
      foot={
        <Foot>
          {current.error ? (
            <Notice tone="danger" icon="triangle-alert">
              {current.error}
            </Notice>
          ) : null}
          <div className="buttons">
            {lost ? (
              <Button tone="primary" className="wide" disabled={!ready} onClick={() => void create(lost)}>
                {current.sending ? t('write.sending') : t('common.retry')}
              </Button>
            ) : (
              <>
                <Button disabled={!ready} onClick={() => void create({ project: chosen?.id ?? null, start: null, revision: null, confirmed: false, agent_review: null, ticket })}>
                  {t('new.create')}
                </Button>
                <Button
                  tone="primary"
                  className="wide"
                  disabled={!ready || !who}
                  onClick={() => void create({ project: chosen?.id ?? null, start: who?.id ?? null, revision: who?.revision ?? null, confirmed: false, agent_review: review, ticket })}
                >
                  {current.sending ? t('write.sending') : t('new.create_start')}
                </Button>
              </>
            )}
          </div>
          <p className="note">{t(online ? 'new.hint' : 'offline.no_answer')}</p>
        </Foot>
      }
    >
      <div className="stacked">
        <TicketEntry store={store} disabled={current.sending || lost !== null} />
        <label className="labelled big-label">
          {t('new.what')}
          <textarea
            className="field"
            rows={8}
            placeholder={t('new.placeholder')}
            value={current.text}
            readOnly={current.sending}
            onChange={(event) => edit(store, { text: event.target.value })}
          />
        </label>
        <div className="attach">
          <PictureList store={store} />
          <PickPictures store={store} label={t('write.attach')} className="pick">
            {t('write.photo')}
          </PickPictures>
        </div>
        <Loaded resource={choices}>
          {() => (
            <div className="card selects">
              <label className="select-row">
                <span>{t('new.project')}</span>
                <select
                  value={lost ? (lost.project ?? '') : (chosen?.id ?? '')}
                  disabled={current.sending || lost !== null}
                  onChange={(event) => {
                    rememberProject(event.target.value);
                    edit(store, { target: { project: event.target.value, runner: null } });
                  }}
                >
                  {placed ? null : <option value="">—</option>}
                  {projects.map((other) => (
                    <option key={other.id} value={other.id}>
                      {other.name}
                    </option>
                  ))}
                </select>
                <Icon name="chevron-right" size={18} />
              </label>
              {runners.length > 0 ? (
                <label className="select-row">
                  <span>{t('new.who')}</span>
                  <select
                    value={lost?.start ?? who?.id ?? ''}
                    disabled={current.sending || lost !== null}
                    onChange={(event) => {
                      if (chosen) rememberRunner('task', chosen.id, event.target.value);
                      edit(store, { target: { project: chosen?.id ?? null, runner: event.target.value } });
                    }}
                  >
                    {who ? null : <option value="">—</option>}
                    {runners.map((other) => (
                      <option key={other.id} value={other.id}>
                        {other.name}
                      </option>
                    ))}
                  </select>
                  <Icon name="chevron-right" size={18} />
                </label>
              ) : (
                <p className="select-row subtle">{t('new.no_runner')}</p>
              )}
            </div>
          )}
        </Loaded>
        {who?.description ? <p className="subtle">{who.description}</p> : null}
        {launch && chosen && runners.length > 0 ? (
          <ReviewAtLaunch
            view={launch}
            on={lost ? lost.agent_review === true : review === true}
            disabled={current.sending || lost !== null}
            set={(on) => setReviewed({ project: chosen.id, on })}
          />
        ) : null}
      </div>
      {sheet}
    </Screen>
  );
}
