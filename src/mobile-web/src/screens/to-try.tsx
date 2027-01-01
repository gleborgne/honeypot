// What only the human can try, over all the tasks: ticked when it works, else a point of its task.

import { useState } from 'react';
import { api } from '../api/client';
import type { TryAnswerBody } from '../api/types/TryAnswerBody';
import type { TryRowView } from '../api/types/TryRowView';
import { useResource } from '../state/resource';
import { href } from '../state/router';
import { tell } from '../state/told';
import { Empty, IconButton } from '../ui/controls';
import { GroupTitle } from '../ui/glance';
import { Icon } from '../ui/icons';
import { Loaded, Screen } from '../ui/layout';
import { WritingSheet } from '../ui/writing';
import { useDoing } from './doing';
import { PointCard } from './points-parts';
import { Head } from './reading';

const keyOf = (row: TryRowView) => `${row.task}/${row.document}/${row.id}`;

/** On the Board; the list itself is one tap away. */
export function ToTryEntry({ label }: { label: string }) {
  return (
    <a className="to-try-entry" href="#/to-try">
      <Icon name="pointer" size={18} />
      <span className="grow">{label}</span>
      <Icon name="chevron-right" size={18} />
    </a>
  );
}

export function ToTry() {
  const read = useResource('to-try', api.tries);
  const { run, disabled } = useDoing();
  // The row whose trouble is being written, and the words of each: closing the sheet keeps them.
  const [wrong, setWrong] = useState<TryRowView | null>(null);
  const [notes, setNotes] = useState<Record<string, string>>({});
  const off = disabled || !read.fresh;

  const answer = async (row: TryRowView, given: Omit<TryAnswerBody, 'text'>) => {
    const done = await run(() => api.answerTry(row, { ...given, text: row.text }));
    if (!done) return false;
    const undo = given.verdict === null ? null : () => void answer(row, { verdict: null });
    tell({ text: done.value.text, undo });
    return true;
  };
  const note = wrong ? (notes[keyOf(wrong)] ?? '') : '';
  const write = (row: TryRowView, text: string) => setNotes((all) => ({ ...all, [keyOf(row)]: text }));
  const send = async (row: TryRowView) => {
    const words = note.trim();
    if (!(await answer(row, words ? { verdict: 'ko', note: words } : { verdict: 'ko' }))) return;
    write(row, '');
    setWrong(null);
  };

  const view = read.data;
  return (
    <Screen className="points" header={<Head title={view?.title ?? ''} home="#/" />}>
      <Loaded resource={read}>
        {(found) => (
          <>
            {found.groups.length === 0 ? <Empty title={found.about} /> : <p className="meta">{found.about}</p>}
            {found.groups.map((group) => (
              <section className="gl-list" key={group.title}>
                <GroupTitle title={group.title} count={group.rows.length} />
                <PointCard>
                  {group.rows.map((row) => (
                    <li className="pt to-try" key={keyOf(row)}>
                      <label className="pt-box">
                        <input type="checkbox" aria-label={row.tick} checked={false} disabled={off} onChange={() => void answer(row, { verdict: 'ok' })} />
                        <span aria-hidden="true" />
                      </label>
                      <div className="to-try-words">
                        <span>{row.text}</span>
                        <a className="meta" href={href('tasks', row.task)}>
                          {row.task_title}
                        </a>
                      </div>
                      <IconButton icon="thumbs-down" label={found.not_right} aria-haspopup="dialog" disabled={off} onClick={() => setWrong(row)} />
                    </li>
                  ))}
                </PointCard>
              </section>
            ))}
          </>
        )}
      </Loaded>
      {wrong && view ? (
        <WritingSheet
          title={view.not_right}
          about={wrong.text}
          placeholder={view.note}
          send={view.send}
          text={note}
          edit={(text) => write(wrong, text)}
          optional
          busy={disabled}
          problem={null}
          done={() => void send(wrong)}
          onClose={() => setWrong(null)}
        />
      ) : null}
    </Screen>
  );
}
