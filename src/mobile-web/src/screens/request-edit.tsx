// What was asked of a task: its title, its words, its files.

import { useEffect, useState, type ReactNode } from 'react';
import { api } from '../api/client';
import type { RequestEditView } from '../api/types/RequestEditView';
import { useWords } from '../i18n/strings';
import { blank, edit, submit } from '../state/draft';
import { refresh, useResource } from '../state/resource';
import { go, href } from '../state/router';
import { useStore } from '../state/store';
import { tell } from '../state/told';
import { Button, IconButton, IconLink, Notice } from '../ui/controls';
import { Icon } from '../ui/icons';
import { Foot, Loaded, Screen, Title, useOnline } from '../ui/layout';
import { PickPictures, PictureList } from '../ui/pictures';
import { failure } from './failure';

export function RequestEdit({ id }: { id: string }) {
  const { t } = useWords();
  const request = useResource(`request-edit:${id}`, () => api.requestEdit(id), false);
  // What is written starts from one reading, which the PC compares with what is there when it is
  // saved. A later reading must not take the place of the words.
  const [first, setFirst] = useState<RequestEditView | null>(null);
  useEffect(() => {
    if (request.fresh && request.data) setFirst((known) => known ?? request.data ?? null);
  }, [request.fresh, request.data]);
  const back = href('tasks', id, 'file');
  const header = (
    <header className="page-head">
      <IconLink icon="x" label={t('common.close')} to={back} />
      <Title>{t('request_edit.title')}</Title>
      <span className="spacer" />
    </header>
  );
  if (first) return <Form id={id} view={first} header={header} back={back} />;
  return (
    <Screen header={header}>
      <Loaded resource={request}>{() => <p role="status">{t('common.loading')}</p>}</Loaded>
    </Screen>
  );
}

function Form({ id, view, header, back }: { id: string; view: RequestEditView; header: ReactNode; back: string }) {
  const words = useWords();
  const { t } = words;
  const online = useOnline();
  const [store] = useState(() => {
    const made = blank();
    edit(made, { text: view.text });
    return made;
  });
  const current = useStore(store);
  const [title, setTitle] = useState(view.title);
  const [removed, setRemoved] = useState<string[]>([]);
  const files = view.files.filter((file) => !removed.includes(file.name));
  const { sending } = current;
  const ready = online && !sending && current.pending === 0 && title.trim() !== '';
  const save = async () => {
    const done = await submit(
      store,
      (key, text, images) => api.saveRequest(id, { key, title: title.trim(), text, removed, images, seen: view.seen }),
      (error) => failure(words, error, true),
    );
    refresh();
    if (!done) return;
    tell({ text: t('request_edit.saved') });
    go(back, true);
  };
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
          <Button tone="primary" disabled={!ready} onClick={() => void save()}>
            {sending ? t('write.sending') : t(current.error ? 'common.retry' : 'common.save')}
          </Button>
          <p className="gl-small">{t('request_edit.note')}</p>
        </Foot>
      }
    >
      <div className="stacked">
        <label className="labelled">
          {t('request_edit.name')}
          <input
            type="text"
            className="field"
            value={title}
            readOnly={sending}
            onChange={(event) => {
              setTitle(event.target.value);
              // Something else to save: not the same send any more.
              edit(store, {});
            }}
          />
        </label>
        <label className="labelled">
          {t('request_edit.text')}
          <textarea className="field" rows={9} value={current.text} readOnly={sending} onChange={(event) => edit(store, { text: event.target.value })} />
        </label>
        <section className="stacked" aria-label={t('request_edit.files')}>
          <h2 className="gl-title">{t('request_edit.files')}</h2>
          {files.map((file) => (
            <div key={file.name} className="row-card file-row">
              <Icon name="paperclip" size={18} />
              <span className="grow">{file.name}</span>
              <IconButton
                icon="x"
                label={t('write.remove_image', { name: file.name })}
                disabled={sending}
                onClick={() => {
                  setRemoved([...removed, file.name]);
                  edit(store, {});
                }}
              />
            </div>
          ))}
          <PictureList store={store} />
          <PickPictures store={store} label={t('request_edit.photo')} className="pick">
            {t('request_edit.photo')}
          </PickPictures>
        </section>
      </div>
    </Screen>
  );
}
