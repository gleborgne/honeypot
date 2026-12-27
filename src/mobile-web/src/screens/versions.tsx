// Two versions of one file of a team, one under the other, and which one stays.

import { useLayoutEffect, useRef, useState } from 'react';
import { api } from '../api/client';
import { ApiError } from '../api/http';
import type { SettleView } from '../api/types/SettleView';
import type { VersionGesture } from '../api/types/VersionGesture';
import type { VersionsPageView } from '../api/types/VersionsPageView';
import type { VersionView } from '../api/types/VersionView';
import { useWords } from '../i18n/strings';
import { draft, edit } from '../state/draft';
import { useResource } from '../state/resource';
import { go, href } from '../state/router';
import { useStore } from '../state/store';
import { Button, ButtonLink, Notice } from '../ui/controls';
import { Foot, Loaded, Screen } from '../ui/layout';
import { WritingSheet } from '../ui/writing';
import { Away, useActing } from './acting';
import { Head } from './reading';
import { SkipTeam } from './turn';

function Version({ version }: { version: VersionView }) {
  const box = useRef<HTMLPreElement>(null);
  // Opens on what this version brings, not on the first lines both share.
  useLayoutEffect(() => {
    const line = box.current?.querySelector<HTMLElement>('.tm-added');
    if (box.current && line) box.current.scrollTop = line.offsetTop - box.current.clientHeight / 3;
  }, []);
  return (
    <section className="card tm-version">
      <div>
        <h2>{version.title}</h2>
        {version.said ? <p className="tm-meta">{version.said}</p> : null}
      </div>
      {version.lines.length > 0 ? (
        <pre ref={box} className="tm-code" tabIndex={0} role="group" aria-label={version.title}>
          {version.lines.map((line, index) => (
            <span key={index} className={line.added ? 'tm-added' : undefined}>
              {line.added ? '+ ' : '  '}
              {line.text}
              {'\n'}
            </span>
          ))}
        </pre>
      ) : null}
      {version.note ? <p className="tm-meta">{version.note}</p> : null}
    </section>
  );
}

function Settle({ view, which, settle, fresh }: { view: VersionsPageView; which: string; settle: SettleView; fresh: boolean }) {
  const acting = useActing(view.task, fresh);
  const store = draft(`versions:${settle.request}`);
  const text = useStore(store).text;
  const [writing, setWriting] = useState(false);
  const send = async (keep: VersionGesture, label: string) => {
    const words = keep === 'say' ? text.trim() : null;
    const done = await acting.act({
      what: [keep, words],
      label,
      confirm: settle.confirm,
      send: (key, confirmed) => api.settleVersions(view.task, which, { key, keep, text: words, confirmed }),
    });
    // Answered elsewhere: the page says by whom once it is read again.
    if (done !== 'done') return;
    edit(store, { text: '' });
    // The choice is made: the team it was asked by says what goes on.
    go(href('tasks', view.task, 'team', which), true);
  };
  return (
    <Foot>
      {acting.notice}
      <Button disabled={acting.blocked} onClick={() => void send('left', settle.keep_left)}>
        {settle.keep_left}
      </Button>
      <Button disabled={acting.blocked} onClick={() => void send('right', settle.keep_right)}>
        {settle.keep_right}
      </Button>
      {settle.say ? (
        <Button
          disabled={acting.blocked}
          onClick={() => {
            acting.forget();
            setWriting(true);
          }}
        >
          {settle.say}
        </Button>
      ) : null}
      <p className="tm-meta">{settle.kept}</p>
      {settle.on_pc ? <p className="tm-meta">{settle.on_pc}</p> : null}
      <Away />
      {writing && settle.say ? (
        <WritingSheet
          title={settle.say}
          about={view.path}
          placeholder={settle.example ?? ''}
          send={settle.say}
          text={text}
          edit={(next) => edit(store, { text: next })}
          busy={acting.busy}
          blocked={acting.blocked}
          problem={acting.problem}
          done={() => void send('say', settle.say ?? '')}
          onClose={() => setWriting(false)}
        />
      ) : null}
      {acting.sheet}
    </Foot>
  );
}

export function Versions({ id, which }: { id: string; which: string }) {
  const { t } = useWords();
  const versions = useResource(`versions:${id}/${which}`, () => api.versions(id, which));
  const view = versions.data;
  const answered = versions.error instanceof ApiError ? versions.error.body.answered?.sentence : undefined;
  return (
    <Screen
      className="team"
      header={
        <Head title={t('team.versions')} home={href('tasks', id, 'team', which)}>
          <SkipTeam task={id} request={which} place="versions" />
        </Head>
      }
      foot={
        answered ? (
          <Foot>
            <ButtonLink tone="primary" to={href('tasks', id, 'team', which)}>
              {t('team.open')}
            </ButtonLink>
          </Foot>
        ) : view?.settle ? (
          <Settle key={view.settle.request} view={view} which={which} settle={view.settle} fresh={versions.fresh} />
        ) : null
      }
    >
      {answered ? (
        <Notice tone="ok" icon="check">
          {answered}
        </Notice>
      ) : null}
      {view ? (
        <>
          {view.settle ? (
            <p className="tm-about">
              <code>{view.path}</code>
              {t('team.about', { what: view.detail })}
            </p>
          ) : (
            <div className="tm-about">
              <code>{view.path}</code>
              <p className="tm-meta">{view.detail}</p>
            </div>
          )}
          {view.read_only ? <p className="notice notice-muted">{view.read_only}</p> : null}
          <Version version={view.left} />
          <Version version={view.right} />
        </>
      ) : answered ? null : (
        <Loaded resource={versions}>{() => null}</Loaded>
      )}
    </Screen>
  );
}
