// A new task: what to do, pictures, project and who does it.

import { useState } from 'react';
import { api } from '../api/client';
import { useWords } from '../i18n/strings';
import { draft, edit, submit } from '../state/draft';
import { useResource } from '../state/resource';
import { go, href } from '../state/router';
import { useStore } from '../state/store';
import { Button, ButtonLink, IconLink, Notice } from '../ui/controls';
import { Icon } from '../ui/icons';
import { Foot, Loaded, Screen, Title, useOnline } from '../ui/layout';
import { PickPictures, PictureList } from '../ui/pictures';
import { failure } from './failure';

export function NewTask() {
  const words = useWords();
  const { t } = words;
  const online = useOnline();
  const choices = useResource('new-task', api.newTaskChoices);
  const store = draft('new-task');
  const current = useStore(store);
  const [project, setProject] = useState<string | null>(null);
  const [runner, setRunner] = useState<string | null>(null);
  const [started, setStarted] = useState<{ id: string; warning: string } | null>(null);

  const projects = choices.data?.projects ?? [];
  const chosen = projects.find((other) => other.id === project) ?? projects[0];
  const runners = chosen?.runners ?? [];
  const who = runners.find((other) => other.id === runner) ?? runners[0];
  const ready = online && !current.sending && current.text.trim() !== '';

  const create = async (start: boolean) => {
    const created = await submit(
      store,
      (key, text, images) =>
        api.createTask({ key, text, images, project: chosen?.id ?? null, start: start ? (who?.id ?? null) : null }),
      (error) => failure(words, error),
    );
    if (!created) return;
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
            <Button disabled={!ready} onClick={() => void create(false)}>
              {t('new.create')}
            </Button>
            <Button tone="primary" className="wide" disabled={!ready || !who} onClick={() => void create(true)}>
              {current.sending ? t('write.sending') : t('new.create_start')}
            </Button>
          </div>
          <p className="note">{t(online ? 'new.hint' : 'offline.no_answer')}</p>
        </Foot>
      }
    >
      <div className="stacked">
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
          <PictureList pictures={current.images} remove={(index) => edit(store, { images: current.images.filter((_, i) => i !== index) })} />
          <PickPictures
            label={t('write.attach')}
            className="pick"
            have={current.images.length}
            add={(more) => edit(store, { images: [...store.get().images, ...more] })}
          >
            {t('write.photo')}
          </PickPictures>
        </div>
        <Loaded resource={choices}>
          {() => (
            <div className="card selects">
              <label className="select-row">
                <span>{t('new.project')}</span>
                <select
                  value={chosen?.id ?? ''}
                  onChange={(event) => {
                    setProject(event.target.value);
                    setRunner(null);
                    edit(store, {});
                  }}
                >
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
                    value={who?.id ?? ''}
                    onChange={(event) => {
                      setRunner(event.target.value);
                      edit(store, {});
                    }}
                  >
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
      </div>
    </Screen>
  );
}
