// The Board as a list: one line for each task, the chips, and what can be answered from a line.

import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it } from 'vitest';
import type { BoardView } from '../api/types/BoardView';
import { App } from '../app';
import { boardLook, chooseLook } from '../state/board-look';
import { refresh } from '../state/resource';
import { draw, gateway, type Route } from './gateway';
import * as sample from './samples';

const quick: BoardView = {
  ...sample.board,
  requests: [{ ...sample.permissionCard, quick: true, command: 'npm test' }, sample.questionCard],
};

function open(hash: string, over: Record<string, Route> = {}) {
  const sent = gateway({
    'GET /api/board': sample.board,
    'GET /api/session': { device_name: 'iPhone', secure: false, version: '0.2.0' },
    ...over,
  });
  location.hash = hash;
  draw(<App />);
  return sent;
}

const chips = () => screen.findByRole('navigation', { name: 'Filter the tasks' });

beforeEach(() => chooseLook('list'));

describe('the compact list', () => {
  it('goes from cards to the list and back, and remembers it', async () => {
    chooseLook('cards');
    open('#/');
    fireEvent.click(await screen.findByRole('button', { name: 'See as a list' }));
    await chips();
    expect(localStorage.getItem('hp.board')).toBe('list');
    fireEvent.click(screen.getByRole('button', { name: 'See as cards' }));
    expect(screen.queryByRole('navigation', { name: 'Filter the tasks' })).toBeNull();
    expect(boardLook.get()).toBe('cards');
  });

  it('shows the counts of the PC, zero included, and marks the chosen one', async () => {
    open('#/');
    const names = within(await chips()).getAllByRole('link');
    expect(names.map((chip) => chip.textContent)).toEqual(['All 2', 'Your turn 1', 'Blocked 0']);
    expect(names.map((chip) => chip.getAttribute('aria-current'))).toEqual(['true', null, null]);
  });

  it('keeps the tasks of a chip, says so in the title, and leaves no step to go back through', async () => {
    open('#/');
    const steps = history.length;
    fireEvent.click(within(await chips()).getByRole('link', { name: 'Your turn 1' }));
    await waitFor(() => expect(location.hash).toBe('#/only/yours'));
    await screen.findByRole('heading', { level: 1, name: '1 waits for you' });
    expect(screen.queryByText('Translate the docs')).toBeNull();
    expect(history.length).toBe(steps);
  });

  it('says in words that a filter keeps nothing', async () => {
    open('#/only/blocked');
    await screen.findByText('No blocked task');
  });

  it('shows what a count of the visit keeps, without a chip for it', async () => {
    open('#/only/circles');
    await screen.findByRole('heading', { level: 1, name: '1 task goes in circles' });
    expect(within(await chips()).queryByRole('link', { current: true })).toBeNull();
    await screen.findByText('Translate the docs');
  });

  it('allows from the line, with the command in sight', async () => {
    const sent = open('#/', { 'GET /api/board': quick, 'POST /api/requests/r1/answer': [204, null] });
    fireEvent.click(await screen.findByRole('button', { name: 'Allow' }));
    screen.getByText('npm test');
    screen.getByText('and 1 other request');
    await waitFor(() => expect(sent.some((call) => call.path === '/api/requests/r1/answer')).toBe(true));
  });

  it('asks the next request of a task afresh, once the first one is answered', async () => {
    let board = quick;
    const sent = open('#/', { 'GET /api/board': () => board });
    fireEvent.click(await screen.findByRole('button', { name: 'Allow' }));
    await screen.findByText('Allowed, this time only.');
    const [first, ...others] = quick.groups;
    board = {
      ...quick,
      requests: [{ ...quick.requests[0]!, id: 'r7', command: 'npm run deploy' }],
      groups: [{ ...first!, rows: first!.rows.map((row) => ({ ...row, request: 'r7' })) }, ...others],
    };
    await act(async () => refresh());
    await screen.findByText('npm run deploy');
    expect(screen.queryByText('Allowed, this time only.')).toBeNull();
    // The buttons came back under the same finger: a tap right now is not for them.
    fireEvent.click(screen.getByRole('button', { name: 'Allow' }));
    expect(sent.some((call) => call.path === '/api/requests/r7/answer')).toBe(false);
  });

  it('gives no button for what must be read first: the line opens the task', async () => {
    open('#/');
    const line = (await screen.findByText('Ship the new pricing page')).closest('a');
    expect(line?.getAttribute('href')).toBe('#/tasks/t1');
    expect(screen.queryByRole('button', { name: 'Allow' })).toBeNull();
  });

  it('marks all as seen from the header, and takes it back', async () => {
    const sent = open('#/', { 'POST /api/visit/seen': { old_mark: 'before' } });
    fireEvent.click(await screen.findByRole('button', { name: 'All seen' }));
    const cancel = await screen.findByRole('button', { name: 'Cancel' });
    await act(async () => fireEvent.click(cancel));
    const undone = sent.find((call) => call.path === '/api/visit/undo');
    expect(undone?.body).toEqual({ mark: 'before' });
  });

  it('keeps the lines that match the words typed', async () => {
    open('#/');
    fireEvent.click(await screen.findByRole('button', { name: 'Search' }));
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'docs' } });
    await screen.findByText('Translate the docs');
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'nothing like it' } });
    screen.getByText('No task matches.');
  });
});
