// One more agent in a task: who, and the first words. They start it, and its conversation opens.

import { confirmedStart } from '../api/answer';
import { api } from '../api/client';
import type { NewAgentBody } from '../api/types/NewAgentBody';
import { useWords } from '../i18n/strings';
import { aim, draft, edit, submit } from '../state/draft';
import { lastChoice, lastOr, lastRunner, rememberRunner } from '../state/last-choice';
import { refresh, useResource } from '../state/resource';
import { agentHref, go, href } from '../state/router';
import { useStore } from '../state/store';
import { startSpec } from '../ui/confirm-answer';
import { Button, IconLink, Notice } from '../ui/controls';
import { Icon } from '../ui/icons';
import { Foot, Loaded, Screen, Title, useOnline } from '../ui/layout';
import { PickPictures, PictureList } from '../ui/pictures';
import { useConfirm } from '../ui/sheet';
import { failure } from './failure';

/** What a start asks for besides the words and the pictures. */
type Asked = Omit<NewAgentBody, 'key' | 'text' | 'images'>;

export function NewAgent({ id }: { id: string }) {
  const words = useWords();
  const { t } = words;
  const online = useOnline();
  const task = useResource(`task:${id}`, () => api.task(id));
  const runners = useResource(`runners:${id}`, () => api.taskRunners(id));
  const store = draft(`new-agent:${id}`);
  const current = useStore(store);
  const last = useStore(lastChoice);
  const { sheet, ask } = useConfirm(!online);

  // A conversation is with one agent: the recipes are started from the menu of the task.
  const agents = (runners.data ?? []).filter((runner) => runner.id.startsWith('agent:'));
  const { runner } = current.target;
  const who = runner === null ? lastOr(agents, lastRunner(last, 'agent', task.data?.project_id)) : agents.find((other) => other.id === runner);
  const said = current.text.trim() !== '' || current.images.length > 0;
  const joins = task.data?.can_add_agent !== false;
  const ready = online && joins && !current.sending && current.pending === 0 && said;
  // A start whose answer never came: it is asked again as it was.
  const lost = current.uncertain === null ? null : (JSON.parse(current.uncertain) as Asked);
  const wanted: Asked | null =
    lost ?? (who && task.data ? { runner: who.id, revision: who.revision, project: task.data.project_id, confirmed: false } : null);

  const start = async (first: Asked) => {
    let asked = first;
    aim(store, { project: null, runner: asked.runner });
    const opened = await submit(
      store,
      (key, text, images) => {
        const send = (confirmed: boolean) => {
          asked = { ...asked, confirmed };
          return api.addAgent(id, { key, text, images, ...asked });
        };
        if (asked.confirmed) return send(true);
        const chosen = agents.find((other) => other.id === asked.runner);
        return confirmedStart(chosen?.confirm ?? null, (confirm, why) => ask(startSpec(words, confirm, why, chosen?.name ?? '')), send);
      },
      (error) => failure(words, error, true),
      () => JSON.stringify(asked),
    );
    refresh();
    if (!opened) return;
    const { place } = opened.value;
    go(place ? agentHref(id, place) : href('tasks', id, 'agents'), true);
  };

  return (
    <Screen
      header={
        <header className="page-head">
          <IconLink icon="x" label={t('common.close')} to={href('tasks', id, 'agents')} />
          <Title>{t('new_agent.title')}</Title>
          <span className="spacer" />
        </header>
      }
      foot={
        <Foot>
          {current.error ? (
            <Notice tone="danger" icon="triangle-alert">
              {current.error}
            </Notice>
          ) : null}
          <Button tone="primary" disabled={!ready || !wanted} onClick={() => wanted && void start(wanted)}>
            {current.sending ? t('write.sending') : t(current.error ? 'common.retry' : 'write.send')}
          </Button>
          <p className="note">{t(!online ? 'offline.no_answer' : joins ? 'new_agent.hint' : 'new_agent.closed')}</p>
        </Foot>
      }
    >
      <Loaded resource={runners}>
        {() => (
          <div className="stacked">
            {agents.length > 0 ? (
              <label className="select-row card">
                <span>{t('new_agent.who')}</span>
                <select
                  value={lost?.runner ?? who?.id ?? ''}
                  disabled={current.sending || lost !== null}
                  onChange={(event) => {
                    if (task.data?.project_id) rememberRunner('agent', task.data.project_id, event.target.value);
                    edit(store, { target: { project: null, runner: event.target.value } });
                  }}
                >
                  {who ? null : <option value="">—</option>}
                  {agents.map((other) => (
                    <option key={other.id} value={other.id}>
                      {other.name}
                    </option>
                  ))}
                </select>
                <Icon name="chevron-right" size={18} />
              </label>
            ) : (
              <p className="subtle">{t('new.no_runner')}</p>
            )}
            {who?.description ? <p className="subtle">{who.description}</p> : null}
            <label className="labelled">
              {t('new_agent.message')}
              <textarea
                className="field"
                rows={6}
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
          </div>
        )}
      </Loaded>
      {sheet}
    </Screen>
  );
}
