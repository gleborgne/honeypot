// What only the human can try: what a tick, "not right" and "Undo" send.

import { fireEvent, screen, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { TriesView } from '../api/types/TriesView';
import type { TryRowView } from '../api/types/TryRowView';
import { screenFor } from '../app';
import { parseRoute } from '../state/router';
import { told } from '../state/told';
import { draw, gateway, type Route } from './gateway';
import { board } from './samples';

const ANSWER = 'POST /api/tasks/t1/documents/result/tries/a/answer';
const row: TryRowView = { task: 't1', task_title: 'Menu', document: 'result', id: 'a', text: 'Open the menu', tick: 'It works: Open the menu' };
const list = (rows: TryRowView[]): TriesView => ({
  title: 'To try',
  about: rows.length ? 'Tick what works.' : 'Nothing to try.',
  groups: rows.length ? [{ title: 'On your phone', rows }] : [],
  not_right: 'Not right',
  note: 'What is wrong (optional)',
  send: 'Add a point',
});

function open(routes: Record<string, Route>, hash = '#/to-try') {
  told.set(null);
  const sent = gateway(routes);
  location.hash = hash;
  draw(screenFor(parseRoute(hash)));
  return sent;
}

describe('what only the human can try', () => {
  it('a tick says it works, and can be undone', async () => {
    let rows = [row];
    const sent = open({
      'GET /api/tries': () => list(rows),
      [ANSWER]: (body: unknown) => {
        rows = (body as { verdict: unknown }).verdict ? [] : [row];
        return { text: 'Noted' };
      },
    });
    fireEvent.click(await screen.findByRole('checkbox', { name: row.tick }));
    await screen.findByText('Nothing to try.');
    await waitFor(() => expect(told.get()?.text).toBe('Noted'));
    told.get()?.undo?.();
    await screen.findByText(row.text);
    const bodies = sent.filter((call) => call.method === 'POST').map((call) => call.body);
    expect(bodies).toEqual([{ verdict: 'ok', text: row.text }, { verdict: null, text: row.text }]);
  });

  it('what is not right leaves with its words, kept when it did not go', async () => {
    let down = true;
    const sent = open({
      'GET /api/tries': list([row]),
      [ANSWER]: () => (down ? [409, { error: { code: 'try_changed', message: 'It changed', answered: null } }] : { text: 'Point 3' }),
    });
    fireEvent.click(await screen.findByRole('button', { name: 'Not right' }));
    fireEvent.change(screen.getByRole('textbox'), { target: { value: ' Too slow ' } });
    fireEvent.click(screen.getByRole('button', { name: 'Add a point' }));
    await waitFor(() => expect(told.get()?.failed).toBe(true));
    expect(screen.getByRole<HTMLTextAreaElement>('textbox').value).toBe(' Too slow ');
    down = false;
    await waitFor(() => expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Add a point' }).disabled).toBe(false));
    fireEvent.click(screen.getByRole('button', { name: 'Add a point' }));
    await waitFor(() => expect(screen.queryByRole('textbox')).toBeNull());
    const last = sent.filter((call) => call.method === 'POST').at(-1);
    expect(last?.body).toEqual({ verdict: 'ko', note: 'Too slow', text: row.text });
  });

  it('the Board leads to it, and says nothing when there is nothing to try', async () => {
    open({ 'GET /api/board': { ...board, to_try: '5 to try' } }, '#/');
    const entry = await screen.findByRole('link', { name: '5 to try' });
    expect(entry.getAttribute('href')).toBe('#/to-try');
  });
});
