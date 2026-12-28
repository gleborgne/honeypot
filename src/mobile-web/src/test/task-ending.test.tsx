// What ends a task from the menu of its header: ending it, closing it, deleting it.

import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { DeletionView } from '../api/types/DeletionView';
import type { TaskView } from '../api/types/TaskView';
import { screenFor } from '../app';
import { useRoute } from '../state/router';
import { ARM_MS } from '../ui/sheet';
import { draw, gateway, type Route } from './gateway';
import * as sample from './samples';

const CONTROL = '/api/tasks/t1/control';
const DELETE = '/api/tasks/t1/delete';
const over: Partial<TaskView> = { can_pause: false, can_cancel: false, can_close: true, can_end_and_close: false };
const deletion: DeletionView = {
  token: 'seen-1',
  running: true,
  title: 'Delete “Ship the new pricing page”?',
  text: ['Everything goes for good.'],
  lost_title: 'This work would be lost:',
  lost: [{ what: '3 changed files', place: 'app, folder front' }],
  more: null,
  button: 'Delete everything',
};

function Page() {
  return screenFor(useRoute());
}

async function menu(task: Partial<TaskView> = {}, routes: Record<string, Route> = {}) {
  const sent = gateway({
    'GET /api/tasks/t1': { ...sample.task, ...task },
    'GET /api/tasks/t1/thread': sample.thread,
    'GET /api/tasks/t1/deletion': deletion,
    ...routes,
  });
  location.hash = '#/tasks/t1';
  draw(<Page />);
  fireEvent.click(await screen.findByRole('button', { name: 'Other actions' }));
  return (path: string) => sent.filter((call) => call.method === 'POST' && call.path === path).map((call) => call.body);
}

const press = (name: string) => fireEvent.click(screen.getByRole('button', { name }));
const armed = () => act(() => vi.advanceTimersByTimeAsync(ARM_MS + 50));

beforeEach(() => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
});
afterEach(() => {
  vi.useRealTimers();
});

describe('the menu of a task', () => {
  it('closes a finished task after a yes, and goes back to the board', async () => {
    const posted = await menu(over);
    expect(screen.queryByRole('button', { name: 'End the task' })).toBeNull();
    press('Close the task');
    screen.getByRole('dialog', { name: 'Close this task?' });
    await armed();
    expect(posted(CONTROL)).toEqual([]);
    press('Yes, close the task');
    await waitFor(() => expect(location.hash).toBe('#/'));
    expect(posted(CONTROL)).toEqual([{ action: 'close', confirmed: true, execution: 'run-a' }]);
  });

  it('ends a task still going, alone or with its closing', async () => {
    const posted = await menu();
    screen.getByRole('button', { name: 'End the task' });
    expect(screen.queryByRole('button', { name: 'Close the task' })).toBeNull();
    press('End and close');
    await armed();
    press('Yes, end and close');
    await waitFor(() => expect(location.hash).toBe('#/'));
    expect(posted(CONTROL)).toEqual([{ action: 'end_and_close', confirmed: true, execution: 'run-a' }]);
  });

  it('stays on the task and says why when the PC refuses to close it', async () => {
    await menu(over, { [`POST ${CONTROL}`]: [409, { error: { code: 'agent_talking', message: 'An agent is answering.', answered: null } }] });
    press('Close the task');
    await armed();
    press('Yes, close the task');
    await screen.findByText('An agent is answering.');
    expect(location.hash).toBe('#/tasks/t1');
  });

  it('says what a deletion would lose, then deletes for good', async () => {
    const posted = await menu({}, { [`POST ${DELETE}`]: { warning: null } });
    press('Delete the task');
    const sheet = within(await screen.findByRole('dialog', { name: deletion.title }));
    sheet.getByText('3 changed files');
    // A double tap does not go through.
    press('Delete everything');
    expect(posted(DELETE)).toEqual([]);
    await armed();
    press('Delete everything');
    await waitFor(() => expect(location.hash).toBe('#/'));
    expect(posted(DELETE)).toEqual([{ token: 'seen-1', running: true }]);
  });

  it('shows the list again when more would be lost', async () => {
    let shown = deletion;
    const posted = await menu({}, {
      'GET /api/tasks/t1/deletion': () => shown,
      [`POST ${DELETE}`]: () => {
        shown = { ...deletion, token: 'seen-2', lost: [{ what: '4 changed files', place: 'app' }] };
        return [409, { error: { code: 'deletion_unconfirmed', message: 'Read the list again.', answered: null } }];
      },
    });
    press('Delete the task');
    await screen.findByText('3 changed files');
    await armed();
    press('Delete everything');
    await screen.findByText('4 changed files');
    screen.getByText('Read the list again.');
    expect(posted(DELETE)).toHaveLength(1);
    expect(location.hash).toBe('#/tasks/t1');
  });

  it('tells what could not be removed', async () => {
    await menu({}, { [`POST ${DELETE}`]: { warning: 'Some files are still there.' } });
    press('Delete the task');
    await screen.findByText('3 changed files');
    await armed();
    press('Delete everything');
    await screen.findByText('Some files are still there.');
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Back to the tasks' }));
    await waitFor(() => expect(location.hash).toBe('#/'));
  });
});

describe('the title of a task', () => {
  it('holds in one line, and a tap shows it whole', async () => {
    await menu();
    press('Cancel');
    const title = within(screen.getByRole('heading', { level: 1 })).getByRole('button');
    expect(title.getAttribute('aria-expanded')).toBe('false');
    fireEvent.click(title);
    expect(title.getAttribute('aria-expanded')).toBe('true');
  });
});
