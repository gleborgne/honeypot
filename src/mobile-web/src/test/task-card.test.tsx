// The cards of the Board: small once the task is over, and their menu.

import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { BoardView } from '../api/types/BoardView';
import type { TaskRow } from '../api/types/TaskRow';
import { screenFor } from '../app';
import { boardLook } from '../state/board-look';
import { openCards } from '../state/open-cards';
import { refresh } from '../state/resource';
import { useRoute } from '../state/router';
import { ARM_MS } from '../ui/sheet';
import { draw, gateway, type Route } from './gateway';
import * as sample from './samples';

const CONTROL = '/api/tasks/t9/control';
const moving = sample.board.groups[1]!;
const over: TaskRow = {
  ...moving.rows[0]!,
  id: 't9',
  title: 'Sort the icons',
  sentence: 'Every icon has its name.',
  mood: 'plain',
  circles: false,
  menu: { ...sample.menu, can_pause: false, can_cancel: false, can_close: true, can_end_and_close: false },
};

function boardWith(row: TaskRow): BoardView {
  return { ...sample.board, groups: [moving, { kind: 'finished', title: 'Finished', closes: [row.id], rows: [row] }] };
}

function Page() {
  return screenFor(useRoute());
}

async function open(row: Partial<TaskRow> = {}, routes: Record<string, Route> = {}) {
  const sent = gateway({ 'GET /api/board': boardWith({ ...over, ...row }), ...routes });
  location.hash = '#/';
  draw(<Page />);
  await screen.findByText(over.title);
  return (path: string) => sent.filter((call) => call.method === 'POST' && call.path === path).map((call) => call.body);
}

const press = (name: string) => fireEvent.click(screen.getByRole('button', { name }));
const peek = async () => {
  press(ACTIONS);
  fireEvent.click(await screen.findByRole('button', { name: 'Preview' }));
};
const armed = () => act(() => vi.advanceTimersByTimeAsync(ARM_MS + 50));
const DETAILS = 'Details of “Sort the icons”';
const ACTIONS = 'Actions on “Sort the icons”';

beforeEach(() => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  boardLook.set('cards');
  openCards.set(new Set());
});
afterEach(() => void vi.useRealTimers());

describe('the card of a finished task', () => {
  it('shows the dated outcome and limits in the preview', async () => {
    await open({ recap: [['Reported limitation', 'Battery use was only simulated.']], recap_when: 'at 12:45' }, {});
    await peek();
    expect(await screen.findByText(/Battery use was only simulated/)).toBeTruthy();
    expect(screen.getByText(/Latest recap/)).toBeTruthy();
  });

  it('reads the referenced version in place without marking the task or the document read', async () => {
    const source = { item: null, id: 'document/audit', name: 'audit', title: 'Findings', version: 3, markdown: 'A recommendation' };
    const load = vi.fn(() => ({ ...sample.document, version: 3, text: '## Evidence' }));
    const posts = await open({ sources: [source] }, { 'GET /api/tasks/t9/documents/audit/versions/3': load });
    await peek();
    for (let i = 0; i < 2; i++) {
      press('Findings · v3');
      await screen.findByRole('heading', { name: 'Evidence' });
      press('Back to summary');
    }
    expect(load).toHaveBeenCalledTimes(1);
    expect(posts('/api/tasks/t9/documents/audit/read/3')).toEqual([]);
    expect(location.hash).toBe('#/');
  });

  it('keeps the document open until a newer edition is explicitly requested', async () => {
    const source = { item: 'C3', id: 'editor/topic/0', name: 'audit', title: 'Findings', version: 3, markdown: 'A recommendation' };
    let board = boardWith({ ...over, sources: [source] });
    await open({}, {
      'GET /api/board': () => board,
      'GET /api/tasks/t9/documents/audit/versions/3': { ...sample.document, version: 3, text: '## C3 Evidence' },
    });
    await peek();
    press('Findings · v3 · C3');
    await screen.findByRole('heading', { name: 'C3 Evidence' });
    board = boardWith({ ...over, sources: [{ ...source, version: 4 }], warning: 'Check again' });
    await act(async () => refresh());
    const dialog = within(screen.getByRole('dialog'));
    await dialog.findByText('Check again');
    dialog.getByRole('heading', { name: 'C3 Evidence' });
    press('Update available · Refresh');
    dialog.getByRole('button', { name: 'Findings · v4 · C3' });
  });

  it('starts small, and a tap on the chevron shows the rest, then hides it', async () => {
    await open();
    expect(screen.queryByText(over.sentence)).toBeNull();
    press(DETAILS);
    screen.getByText(over.sentence);
    expect(screen.getByRole('button', { name: DETAILS }).getAttribute('aria-expanded')).toBe('true');
    expect(location.hash).toBe('#/');
    press(DETAILS);
    expect(screen.queryByText(over.sentence)).toBeNull();
  });

  it('keeps an alert in sight', async () => {
    await open({ mood: 'alert' });
    screen.getByText(over.sentence);
  });

  it('leaves the task that goes on whole', async () => {
    await open();
    screen.getByText(moving.rows[0]!.sentence);
    expect(screen.queryByRole('button', { name: 'Details of “Translate the docs”' })).toBeNull();
    screen.getByRole('button', { name: 'Actions on “Translate the docs”' });
  });
});

describe('the menu of a card', () => {
  it('closes the task after a yes, and stays on the Board', async () => {
    const posted = await open();
    press(ACTIONS);
    await screen.findByRole('dialog', { name: over.title });
    fireEvent.click(await screen.findByRole('button', { name: 'Close the task' }));
    await armed();
    press('Yes, close the task');
    await waitFor(() => expect(posted(CONTROL)).toEqual([{ action: 'close', confirmed: true, execution: 'run-a' }]));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(location.hash).toBe('#/');
  });

  it('says why the PC refuses, and opens again afterwards', async () => {
    await open({}, { [`POST ${CONTROL}`]: [409, { error: { code: 'agent_talking', message: 'An agent is answering.', answered: null } }] });
    press(ACTIONS);
    fireEvent.click(await screen.findByRole('button', { name: 'Close the task' }));
    await armed();
    press('Yes, close the task');
    await screen.findByText('An agent is answering.');
    fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Close' }));
    expect(screen.queryByRole('dialog')).toBeNull();
    press(ACTIONS);
    await screen.findByRole('button', { name: 'Close the task' });
  });

  it('still says what a deletion left behind once the card is gone', async () => {
    let board = boardWith(over);
    await open({}, {
      'GET /api/board': () => board,
      'GET /api/tasks/t9/deletion': { token: 'seen', running: false, title: 'Delete it?', text: [], lost_title: null, lost: [], more: null, button: 'Delete' },
      'POST /api/tasks/t9/delete': { warning: 'Some files are still there.' },
    });
    press(ACTIONS);
    fireEvent.click(await screen.findByRole('button', { name: 'Delete the task' }));
    await screen.findByRole('button', { name: 'Delete' });
    await armed();
    press('Delete');
    await screen.findByText('Some files are still there.');
    board = { ...sample.board, groups: [moving] };
    await act(async () => refresh());
    await waitFor(() => expect(screen.queryByRole('button', { name: ACTIONS })).toBeNull());
    screen.getByText('Some files are still there.');
  });

  it('offers to pause a task still going', async () => {
    const posted = await open({ menu: { ...over.menu, can_close: false, can_pause: true } });
    press(ACTIONS);
    fireEvent.click(await screen.findByRole('button', { name: 'Pause' }));
    await waitFor(() => expect(posted(CONTROL)).toEqual([{ action: 'pause', confirmed: false, execution: 'run-a' }]));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('opens at once: nothing is asked of the PC, and what the Board says later counts', async () => {
    let board = boardWith(over);
    const asked = vi.fn();
    await open({}, { 'GET /api/board': () => board, 'GET /api/tasks/t9': asked });
    press(ACTIONS);
    screen.getByRole('button', { name: 'Close the task' });
    board = boardWith({ ...over, menu: { ...over.menu, can_close: false } });
    await act(async () => refresh());
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Close the task' })).toBeNull());
    screen.getByRole('button', { name: 'Preview' });
    expect(asked).not.toHaveBeenCalled();
  });

  it('can be left without doing anything', async () => {
    const posted = await open();
    press(ACTIONS);
    fireEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(posted(CONTROL)).toEqual([]);
  });
});
