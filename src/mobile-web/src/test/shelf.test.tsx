// Where a task is put on the Board: snoozed, pinned, reopened, closed with the others; and the Board
// of one project.

import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it } from 'vitest';
import type { BoardView } from '../api/types/BoardView';
import type { TaskRow } from '../api/types/TaskRow';
import { screenFor } from '../app';
import { boardLook } from '../state/board-look';
import { chooseProject, project } from '../state/project';
import { useRoute } from '../state/router';
import { tell } from '../state/told';
import { draw, gateway, type Route } from './gateway';
import * as sample from './samples';

const moving = sample.board.groups[1]!;
const TITLE = moving.rows[0]!.title;
const row = (id: string, title: string): TaskRow => ({ ...moving.rows[0]!, id, title, mood: 'plain', circles: false });

function Page() {
  return screenFor(useRoute());
}

function open(routes: Record<string, Route> = {}, hash = '#/') {
  const sent = gateway({ 'GET /api/board': { ...sample.board, groups: [moving] }, ...routes });
  location.hash = hash;
  draw(<Page />);
  return () => sent.filter((call) => call.method === 'POST' && !call.path.endsWith('/opened')).map((call) => [call.path, call.body]);
}

const press = async (name: string | RegExp) => fireEvent.click(await screen.findByRole('button', { name }));

beforeEach(() => {
  boardLook.set('cards');
  act(() => {
    tell(null);
    chooseProject(null);
  });
});

describe('the menu of a task', () => {
  it('snoozes it for the time chosen, and takes it back', async () => {
    const posted = open();
    await press(`Actions on “${TITLE}”`);
    await press(/^Snooze/);
    const sheet = within(await screen.findByRole('dialog', { name: 'Snooze for' }));
    sheet.getByText('back at 14:30');
    fireEvent.click(sheet.getByRole('button', { name: /4 hours/ }));
    await screen.findByText('Snoozed for 4 hours');
    expect(screen.queryByRole('dialog')).toBeNull();
    await press('Undo');
    await waitFor(() =>
      expect(posted()).toEqual([
        ['/api/tasks/t2/snooze', { hours: 4 }],
        ['/api/tasks/t2/snooze', { hours: null }],
      ]),
    );
  });

  it('pins it, and says why when the PC refuses', async () => {
    const posted = open({ 'POST /api/tasks/t2/pin': [409, { error: { code: 'gone', message: 'This task is gone.', answered: null } }] });
    await press(`Actions on “${TITLE}”`);
    await press(/^Pin/);
    await screen.findByText('This task is gone.');
    expect(posted()).toEqual([['/api/tasks/t2/pin', { on: true }]]);
    expect(screen.queryByRole('button', { name: 'Undo' })).toBeNull();
  });

  it('keeps the pinned tasks right after those that wait, and marks one that waits', async () => {
    const yours = { ...row('t8', 'Mine'), pinned: true };
    const others = ['a', 'b', 'c', 'd', 'e'].map((id) => row(id, `Asked ${id}`));
    const groups = [
      { kind: 'your_turn' as const, title: 'Your turn', closes: [], rows: [...others, yours] },
      { kind: 'pinned' as const, title: 'Pinned', closes: [], rows: [{ ...row('t9', 'Kept'), pinned: true }] },
    ];
    open({ 'GET /api/board': { ...sample.board, requests: [], stopped: [], groups } });
    await screen.findByText('Kept');
    const at = (text: RegExp) => document.body.textContent!.search(text);
    expect(at(/Pinned\d/)).toBeLessThan(at(/Since your last visit/));
    // Behind "more" with the others, nobody would know that it is pinned.
    expect(screen.getByRole('link', { name: /Mine.*Task pinned/ })).toBeTruthy();
    expect(screen.queryByText('Asked e')).toBeNull();
  });

  it('says with a bar at the edge what waits for the human and what is at work', async () => {
    const paused = { ...sample.menu, can_pause: false };
    const groups = [
      { kind: 'your_turn' as const, title: 'Your turn', closes: [], rows: [row('t7', 'First'), row('t8', 'Next')] },
      { kind: 'pinned' as const, title: 'Pinned', closes: [], rows: [
        { ...row('t9', 'Kept at work'), menu: { ...sample.menu, can_pause: true } },
        { ...row('t10', 'Kept at rest'), menu: paused },
      ] },
      { kind: 'moving' as const, title: 'Moving', closes: [], rows: [{ ...row('t11', 'At work'), menu: paused }] },
      { kind: 'finished' as const, title: 'Finished', closes: [], rows: [row('t12', 'Over')] },
    ];
    open({ 'GET /api/board': { ...sample.board, requests: [], stopped: [], groups } });
    await screen.findByText('At work');
    const edge = (title: string) => screen.getByText(title).closest('li')!.className.match(/edge-\w+/)?.[0];
    expect(['Next', 'Kept at work', 'At work', 'Kept at rest', 'Over'].map(edge)).toEqual(['edge-yours', 'edge-run', 'edge-run', undefined, undefined]);
    expect(screen.getByText('Next').closest('li')!.querySelector('.tile')).toBeNull();
  });

  it('reopens a closed task without starting it', async () => {
    const shelf = { snooze: [], can_wake: false, can_pin: false, can_unpin: false, can_reopen: true };
    const posted = open({ 'GET /api/board': { ...sample.board, groups: [{ ...moving, rows: [{ ...moving.rows[0]!, menu: { ...sample.menu, shelf } }] }] } });
    await press(`Actions on “${TITLE}”`);
    await screen.findByText('Nothing starts');
    expect(screen.queryByRole('button', { name: /^Snooze/ })).toBeNull();
    await press(/^Reopen the task/);
    await screen.findByText('The task is open again');
    expect(posted().map(([path]) => path)).toEqual(['/api/tasks/t2/reopen']);
  });
});

describe('the finished tasks', () => {
  const finished: BoardView = {
    ...sample.board,
    groups: [{ kind: 'finished', title: 'Finished', closes: ['a', 'b'], rows: [row('a', 'Sort the icons'), row('b', 'Fix the menu'), row('c', 'Still talking')] }],
  };

  it('are named, then closed one after the other; the one refused says why', async () => {
    const posted = open({
      'GET /api/board': finished,
      'POST /api/tasks/a/close': [409, { error: { code: 'agent_talking', message: 'An agent is answering.', answered: null } }],
    });
    await press('Close all');
    const sheet = within(await screen.findByRole('dialog', { name: 'Close the 2 finished tasks?' }));
    sheet.getByText('Sort the icons');
    expect(sheet.queryByText('Still talking')).toBeNull();
    expect(posted()).toEqual([]);
    fireEvent.click(sheet.getByRole('button', { name: 'Close all 2' }));
    await sheet.findByText('An agent is answering.');
    expect(posted().map(([path]) => path)).toEqual(['/api/tasks/a/close', '/api/tasks/b/close']);
    await screen.findByText('1 task closed');
    await waitFor(() => fireEvent.click(sheet.getByRole('button', { name: 'Close' })));
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('stay when they are kept', async () => {
    const posted = open({ 'GET /api/board': finished });
    await press('Close all');
    await press('Keep them');
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(posted()).toEqual([]);
  });
});

describe('the Board of one project', () => {
  const projects = [
    { id: 'p1', name: 'docs', detail: '1 task' },
    { id: 'p2', name: 'website', detail: '3 tasks' },
  ];

  it('is chosen in a sheet, named over the tasks, and left in one tap', async () => {
    open({ 'GET /api/board': () => ({ ...sample.board, projects, project: project.get() ? projects[1] : null }) });
    await press('Filter by project');
    await press(/^website/);
    await screen.findByRole('heading', { name: 'website' });
    expect(localStorage.getItem('hp.project')).toBe('p2');
    await press('All projects');
    await waitFor(() => expect(screen.queryByRole('heading', { name: 'website' })).toBeNull());
    expect(localStorage.getItem('hp.project')).toBeNull();
  });

  it('goes back to all of them when the project is gone', async () => {
    chooseProject('p9');
    open({ 'GET /api/board': { ...sample.board, projects } });
    await waitFor(() => expect(project.get()).toBeNull());
  });

  it('is not offered with a single project', async () => {
    open();
    await screen.findByText(TITLE);
    expect(screen.queryByRole('button', { name: 'Filter by project' })).toBeNull();
  });
});

describe('the theme', () => {
  it('is put on the page and kept on the phone, until it follows the phone again', async () => {
    open({}, '#/settings');
    fireEvent.click(await screen.findByRole('radio', { name: 'Dark' }));
    expect(document.documentElement.dataset['theme']).toBe('dark');
    expect(localStorage.getItem('hp.theme')).toBe('dark');
    fireEvent.click(screen.getByRole('radio', { name: 'Like the phone' }));
    expect(document.documentElement.dataset['theme']).toBeUndefined();
    expect(localStorage.getItem('hp.theme')).toBeNull();
  });
});
