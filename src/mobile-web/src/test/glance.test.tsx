// Seeing where every task stands: the last visit, the task that goes in circles, the presence.

import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { TaskView } from '../api/types/TaskView';
import { App, PRESENT_MS, screenFor } from '../app';
import { HIDE_MS } from '../screens/circles';
import { UNDO_MS } from '../screens/since';
import { connection } from '../state/connection';
import { parseRoute } from '../state/router';
import { draw, gateway, type Route, type Sent } from './gateway';
import * as sample from './samples';

const circling: TaskView = {
  ...sample.task,
  circles: {
    alert: 'a1',
    title: 'Goes in circles for 18 min',
    reason: 'The same test fails.',
    attempts: ['10:24', '10:18', '10:11', '10:06'].map((time) => ({ time, line: `failed at ${time}` })),
  },
};

const routes: Record<string, Route> = {
  'GET /api/board': sample.board,
  'GET /api/tasks/t1': circling,
  'GET /api/tasks/t1/thread': sample.thread,
  'GET /api/session': { device_name: 'iPhone', secure: false, version: '0.2.0' },
};

function open(hash: string, over: Record<string, Route> = {}) {
  const sent = gateway({ ...routes, ...over });
  location.hash = hash;
  return { sent, view: draw(screenFor(parseRoute(hash))) };
}

const button = (name: string | RegExp) => screen.getByRole<HTMLButtonElement>('button', { name });
const posts = (sent: Sent[], path: string) => sent.filter((call) => call.method === 'POST' && call.path === path);
const pass = (ms: number) => act(async () => void (await vi.advanceTimersByTimeAsync(ms)));

afterEach(() => void vi.useRealTimers());

describe('the tasks to watch', () => {
  it('are shown open, before those that go on', async () => {
    const [yours, moving] = sample.board.groups;
    const watch = { kind: 'watch', title: 'To watch', closes: [], rows: moving!.rows };
    const calm = { ...moving!, rows: [{ ...moving!.rows[0]!, id: 't3', title: 'Sort the icons', circles: false }] };
    open('#/', { 'GET /api/board': { ...sample.board, groups: [yours!, watch, calm] } });
    const watched = await screen.findByText('Translate the docs');
    screen.getByText('To watch');
    expect(watched.closest('a')?.textContent).toContain(moving!.rows[0]!.project);
    const after = watched.compareDocumentPosition(screen.getByText('Sort the icons'));
    expect(after & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });
});

describe('since the last visit', () => {
  it('gives each count an address of its own', async () => {
    open('#/');
    const count = await screen.findByRole('link', { name: '1 goes in circles' });
    expect(count.getAttribute('href')).toBe('#/only/circles');
  });

  it('shows only those tasks, and all of them on demand', async () => {
    open('#/only/circles');
    const title = await screen.findByRole('heading', { name: '1 task goes in circles' });
    await waitFor(() => expect(document.activeElement).toBe(title));
    screen.getByText('Translate the docs');
    expect(screen.queryByText('Ship the new pricing page')).toBeNull();
    expect(screen.getByRole('link', { name: 'Show all' }).getAttribute('href')).toBe('#/');
  });

  it('takes "all seen" back with the mark it replaced', async () => {
    const { sent } = open('#/', { 'POST /api/visit/seen': { old_mark: 'before' } });
    fireEvent.click(await screen.findByRole('button', { name: 'All seen' }));
    const cancel = await screen.findByRole('button', { name: 'Cancel' });
    expect(posts(sent, '/api/visit/undo')).toHaveLength(0);
    fireEvent.click(cancel);
    await waitFor(() => expect(posts(sent, '/api/visit/undo')[0]?.body).toEqual({ mark: 'before' }));
  });

  it('offers to take it back for a few seconds only', async () => {
    vi.useFakeTimers();
    open('#/', { 'POST /api/visit/seen': { old_mark: 'before' } });
    await pass(0);
    fireEvent.click(button('All seen'));
    await pass(0);
    button('Cancel');
    await pass(UNDO_MS);
    expect(screen.queryByRole('button', { name: 'Cancel' })).toBeNull();
  });
});

describe('the Board while the PC is lost', () => {
  it('stays, and nothing can be answered from it', async () => {
    open('#/');
    await screen.findByRole('link', { name: 'See the request' });
    act(() => connection.set({ online: false, lastSeen: Date.now() }));
    screen.getByText('Translate the docs');
    expect(button('See the request').disabled).toBe(true);
    expect(screen.queryByRole('button', { name: 'All seen' })).toBeNull();
  });
});

describe('a task that goes in circles', () => {
  it('shows its last attempts, then all of them', async () => {
    open('#/tasks/t1');
    await screen.findByText('failed at 10:11');
    expect(screen.queryByText('failed at 10:06')).toBeNull();
    fireEvent.click(button('See the 4 attempts'));
    screen.getByText('failed at 10:06');
  });

  it('hides the alert after a time to change one\'s mind', async () => {
    vi.useFakeTimers();
    const { sent } = open('#/tasks/t1', { 'POST /api/alerts/a1/hide': [204, null] });
    await pass(0);
    fireEvent.click(button('Hide this alert'));
    fireEvent.click(button('Cancel'));
    await pass(HIDE_MS);
    expect(posts(sent, '/api/alerts/a1/hide')).toHaveLength(0);
    fireEvent.click(button('Hide this alert'));
    await pass(HIDE_MS);
    expect(posts(sent, '/api/alerts/a1/hide')).toHaveLength(1);
  });

  it('puts the cursor in the message box to write to the agent', async () => {
    open('#/tasks/t1');
    fireEvent.click(await screen.findByRole('button', { name: 'Write to the agent' }));
    expect(document.activeElement).toBe(screen.getByRole('textbox'));
  });

  it('keeps the page and stops its buttons when the PC is lost', async () => {
    open('#/tasks/t1');
    await screen.findByText('failed at 10:24');
    act(() => connection.set({ online: false, lastSeen: Date.now() }));
    screen.getByText('failed at 10:24');
    expect(button('Write to the agent').disabled).toBe(true);
    expect(button('Hide this alert').disabled).toBe(true);
  });
});

describe('what the page tells the PC', () => {
  it('says a task was opened', async () => {
    const { sent } = open('#/tasks/t1');
    await screen.findByText('failed at 10:24');
    expect(posts(sent, '/api/tasks/t1/opened')).toHaveLength(1);
  });

  it('says someone is there each minute, never in the background', async () => {
    vi.useFakeTimers();
    let state: DocumentVisibilityState = 'visible';
    vi.spyOn(document, 'visibilityState', 'get').mockImplementation(() => state);
    location.hash = '#/';
    const sent = gateway(routes);
    draw(<App />);
    await pass(0);
    const count = () => posts(sent, '/api/visit/present').length;
    const first = count();
    expect(first).toBeGreaterThan(0);
    await pass(PRESENT_MS);
    expect(count()).toBe(first + 1);
    state = 'hidden';
    await pass(3 * PRESENT_MS);
    expect(count()).toBe(first + 1);
  });
});
