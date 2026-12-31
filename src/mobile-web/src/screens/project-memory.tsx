// What each new agent of a project knows: the facts to check, those that are kept, the shared files.

import { useState } from 'react';
import { api } from '../api/client';
import type { FactLine } from '../api/types/FactLine';
import { useWords } from '../i18n/strings';
import { useResource } from '../state/resource';
import { Button, IconButton } from '../ui/controls';
import { GroupTitle } from '../ui/glance';
import { Icon } from '../ui/icons';
import { Loaded } from '../ui/layout';
import { WordsSheet } from '../ui/words-sheet';
import { useProjectChange } from './project-change';

/** The fact being written: a new one, one that is kept, or one an agent proposes. */
type Writing = { of: 'new' | 'kept' | 'proposed'; fact: Pick<FactLine, 'id' | 'text'> };

export function Memory({ id }: { id: string }) {
  const { t } = useWords();
  const memory = useResource(`memory:${id}`, () => api.projectMemory(id));
  const { change, disabled, sheet } = useProjectChange(id);
  const [writing, setWriting] = useState<Writing | null>(null);
  const save = async ({ of, fact }: Writing, text: string) => {
    if (of === 'new') return (await change({ what: 'add_fact', text })) !== null;
    if (of === 'kept') return (await change({ what: 'edit_fact', id: fact.id, text })) !== null;
    return (await change({ what: 'keep_proposal', id: fact.id, text }, { said: { text: t('projects.kept') } })) !== null;
  };
  const remove = (title: string, command: string) => ({
    title,
    text: t('projects.remove_text'),
    command,
    safe: t('common.cancel'),
    button: t('projects.remove'),
  });
  return (
    <Loaded resource={memory}>
      {(page) => (
        <div className="gl-list">
          <p className="subtle">{t('projects.memory_lead')}</p>
          {page.to_check ? <GroupTitle title={page.to_check} /> : null}
          {page.proposals.map((fact) => (
            <section key={fact.id} className="card gl-card waiting">
              <p>{fact.text}</p>
              <span className="gl-small">{fact.by}</span>
              <div className="buttons">
                <Button
                  disabled={disabled}
                  onClick={() =>
                    void change(
                      { what: 'refuse_proposal', id: fact.id },
                      { said: { text: t('projects.refused'), undo: () => void change({ what: 'restore_proposal', id: fact.id }) } },
                    )
                  }
                >
                  {t('projects.refuse')}
                </Button>
                <Button
                  tone="primary"
                  disabled={disabled}
                  onClick={() => void change({ what: 'keep_proposal', id: fact.id, text: null }, { said: { text: t('projects.kept') } })}
                >
                  {t('projects.keep')}
                </Button>
                <IconButton icon="pencil" label={t('projects.reword')} disabled={disabled} onClick={() => setWriting({ of: 'proposed', fact })} />
              </div>
            </section>
          ))}
          <GroupTitle title={t('projects.facts')}>
            <IconButton icon="plus" label={t('projects.add_fact')} disabled={disabled} onClick={() => setWriting({ of: 'new', fact: { id: '', text: '' } })} />
          </GroupTitle>
          {page.facts.length === 0 ? <p className="subtle">{t('projects.facts_none')}</p> : null}
          {page.facts.map((fact) => (
            <div key={fact.id} className="row-card file-row">
              <span className="stack grow">
                <span>{fact.text}</span>
                <span className="subtle">{fact.by}</span>
              </span>
              <IconButton icon="pencil" label={t('projects.edit_fact')} disabled={disabled} onClick={() => setWriting({ of: 'kept', fact })} />
              <IconButton
                icon="trash-2"
                label={t('projects.remove_fact')}
                disabled={disabled}
                onClick={() => void change({ what: 'remove_fact', id: fact.id }, { first: remove(t('projects.remove_fact_title'), fact.text) })}
              />
            </div>
          ))}
          <GroupTitle title={t('projects.files')} />
          {page.files.map((file) => (
            <div key={file.name} className="row-card file-row">
              <Icon name="paperclip" size={18} />
              <span className="grow">{file.name}</span>
              <span className="subtle">{file.size}</span>
              <IconButton
                icon="trash-2"
                label={t('projects.remove_file', { name: file.name })}
                disabled={disabled}
                onClick={() => void change({ what: 'remove_file', name: file.name }, { first: remove(t('projects.remove_file_title'), file.name) })}
              />
            </div>
          ))}
          <p className="gl-small">{t('projects.files_note')}</p>
          {writing ? (
            <WordsSheet
              title={t(writing.of === 'new' ? 'projects.add_fact' : writing.of === 'kept' ? 'projects.edit_fact' : 'projects.reword')}
              label={t('projects.fact')}
              first={writing.fact.text}
              long
              disabled={disabled}
              save={(text) => save(writing, text)}
              onClose={() => setWriting(null)}
            />
          ) : null}
          {sheet}
        </div>
      )}
    </Loaded>
  );
}
