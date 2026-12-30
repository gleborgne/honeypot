// Noting a point from anywhere: the "Add" of the bar, the tab of the task, a message of the thread.

import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { PointsView } from '../api/types/PointsView';
import { screenFor } from '../app';
import { PRESS_MS } from '../screens/message-menu';
import { readTask } from '../state/last-task';
import { useRoute } from '../state/router';
import { tell } from '../state/told';
import { draw, gateway, type Route } from './gateway';
import * as sample from './samples';

const points = (task: string): PointsView => ({
  title: 'Points',
  task,
  count: null,
  add: 'New point',
  note: {
    title: 'New point', placeholder: 'What to do', share: 'Share with the task', keep: 'Keep for me', foot_share: 'No agent starts.',
    foot_keep: 'Only you.', save: 'Note', close: 'Close', send: { label: 'Send to builder', way: { kind: 'task' } },
    pictures: { photo: 'Photo', other: 'Another photo', remove: 'Remove' },
  },
  groups: [],
  closed: null,
  empty: null,
});
const done = { text: 'Point noted', undo: null, open: null, select: 7 };

function Page() {
  return screenFor(useRoute());
}

function open(hash: string, routes: Record<string, Route> = {}) {
  const sent = gateway({
    'GET /api/board': sample.board,
    'GET /api/tasks/t1': sample.task,
    'GET /api/tasks/t1/thread': sample.thread,
    'GET /api/tasks/t1/points': points('Ship the new pricing page'),
    'GET /api/tasks/t2/points': points('Translate the docs'),
    'POST /api/tasks/t1/points': done,
    'POST /api/tasks/t2/points': done,
    'POST /api/tasks/t1/points/send': { text: 'Sent to builder', undo: null, open: null },
    ...routes,
  });
  location.hash = hash;
  draw(<Page />);
  return () => sent.filter((call) => call.method === 'POST' && call.path.includes('/points')).map((call) => ({ path: call.path, body: call.body as Record<string, unknown>, headers: call.headers }));
}

const press = async (name: string | RegExp) => fireEvent.click(await screen.findByRole('button', { name }));
const write = async (text: string) => fireEvent.change(await screen.findByRole('textbox', { name: 'New point' }), { target: { value: text } });

beforeEach(() => {
  readTask(null);
  act(() => tell(null));
});

describe('"Add" in the bar', () => {
  it('asks which task, keeps the words when it changes, and starts no agent', async () => {
    const posted = open('#/');
    await screen.findByText('Translate the docs');
    await press('Add');
    await press(/^A point on a task/);
    const which = within(await screen.findByRole('dialog', { name: 'On which task?' }));
    fireEvent.click(await which.findByRole('button', { name: /Ship the new pricing page/ }));
    await write('The menu is cut');
    await press(/Change/);
    fireEvent.click(await within(await screen.findByRole('dialog', { name: 'On which task?' })).findByRole('button', { name: /Translate the docs/ }));
    expect((await screen.findByRole<HTMLTextAreaElement>('textbox', { name: 'New point' })).value).toBe('The menu is cut');
    await press('Note');
    await screen.findByText('Point noted');
    expect(posted().map(({ path, body }) => [path, body['text']])).toEqual([['/api/tasks/t2/points', 'The menu is cut']]);
  });

  it('starts from the task read last', async () => {
    readTask('t1');
    open('#/');
    await screen.findByText('Translate the docs');
    await press('Add');
    await press(/^A point on a task/);
    await screen.findByRole('button', { name: /Ship the new pricing page.*Change/ });
  });
});

describe('the button that sends at once', () => {
  it('notes the point, then sends that one', async () => {
    const posted = open('#/tasks/t1/points');
    await press('New point');
    await write('The menu is cut');
    await press('Send to builder');
    await screen.findByText('Sent to builder');
    expect(posted().map(({ path }) => path)).toEqual(['/api/tasks/t1/points', '/api/tasks/t1/points/send']);
    expect(posted()[1]!.body).toMatchObject({ ids: [7], way: { kind: 'task' } });
  });

  it('tried again after a cut, uses the same keys: one point, one message', async () => {
    let cut = true;
    const posted = open('#/tasks/t1/points', {
      'POST /api/tasks/t1/points/send': () => (cut ? 'offline' : { text: 'Sent to builder', undo: null, open: null }),
    });
    await press('New point');
    await write('The menu is cut');
    await press('Send to builder');
    await waitFor(() => expect(posted()).toHaveLength(2));
    cut = false;
    await waitFor(() => expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Send to builder' }).disabled).toBe(false));
    await press('Send to builder');
    await screen.findByText('Sent to builder');
    const [first, sent, again, sentAgain] = posted().map(({ body, headers }) => JSON.stringify([body, headers]));
    expect(again).toBe(first);
    expect(sentAgain).toBe(sent);
  });
});

describe('the menu of a message', () => {
  afterEach(() => void vi.useRealTimers());

  it('notes a point that quotes it', async () => {
    const posted = open('#/tasks/t1/thread');
    await screen.findByText('I am on it.');
    fireEvent.click(screen.getAllByRole('button', { name: 'Actions on this message' })[0]!);
    await press('Note a point on this message');
    await write('Too slow');
    await press('Note');
    await waitFor(() => expect(posted()).toHaveLength(1));
    expect(posted()[0]!.body['text']).toBe('Too slow\n\n> builder\n>\n> I am on it.');
  });

  it('opens under a finger that stays, not under one that scrolls', async () => {
    open('#/tasks/t1/thread');
    const words = await screen.findByText('Keep it short');
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const wait = () => act(() => vi.advanceTimersByTimeAsync(PRESS_MS + 20));
    fireEvent.pointerDown(words, { pointerType: 'touch', clientX: 10, clientY: 10 });
    fireEvent.pointerMove(words, { pointerType: 'touch', clientX: 10, clientY: 60 });
    await wait();
    expect(screen.queryByRole('dialog')).toBeNull();
    fireEvent.pointerDown(words, { pointerType: 'touch', clientX: 10, clientY: 10 });
    await wait();
    screen.getByRole('dialog', { name: 'Your message' });
  });
});
