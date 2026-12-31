// The projects: the list, and what is read and changed on the sheet of one.

import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it } from 'vitest';
import type { MemoryPage } from '../api/types/MemoryPage';
import type { PlannedPage } from '../api/types/PlannedPage';
import type { ProjectPage } from '../api/types/ProjectPage';
import type { ProjectRow } from '../api/types/ProjectRow';
import type { PullsPage } from '../api/types/PullsPage';
import { screenFor } from '../app';
import { useRoute } from '../state/router';
import { tell } from '../state/told';
import { ARM_MS } from '../ui/sheet';
import { draw, gateway, type Route } from './gateway';
import * as sample from './samples';

const rows: ProjectRow[] = [
  { id: 'p1', name: 'Shop', place: null, detail: '3 tasks in progress', waits: '2 things wait for you', chat_waits: true },
  { id: 'p2', name: 'Docs', place: 'Project, in the group Perso', detail: 'No task in progress', waits: null, chat_waits: false },
];
const page: ProjectPage = {
  id: 'p1', name: 'Shop', place: null, chat_waits: true, facts: 1, pulls: 0, description: 'The shop.',
  waits_title: '2 things wait for you',
  waits: [
    { kind: 'task', task: 't1', title: 'Pay by card', text: 'Read the plan' },
    { kind: 'facts', task: null, title: 'The agents learned 1 thing', text: 'To keep or not.' },
  ],
  more_waits: null, moves_title: 'No task moves', moves: [], others: null, repos: [{ name: 'shop', text: 'GitHub, branch main' }], week: 'Claude 62 %', next: null,
};
const memory: MemoryPage = {
  to_check: '1 fact to check',
  proposals: [{ id: 'f1', text: 'The build takes 8 minutes.', by: 'Learned by dev' }],
  facts: [{ id: 'k1', text: 'Texts are in two languages.', by: 'You' }],
  files: [],
};
const pulls: PullsPage = {
  title: '1 open pull request', read: null, error: null, fix_tests: false, fix_remarks: false,
  pulls: [{
    url: 'https://github.com/a/b/pull/1', link: 'https://github.com/a/b/pull/1', open: 'Open on GitHub', task: 't1', title: 'Empty the cache', route: '#1  a → main',
    signs: [{ text: 'Tests pass', tone: 'good' }], yours: true, trouble: null, failed: null,
    remarks: [{ author: 'passer-by', place: null, text: 'Shorter name', stranger: 'This person may not write here.' }], more: null, can_repair: true,
  }],
};
const planned: PlannedPage = {
  repeats: [{
    id: 'r1', fields: { title: 'Update the libraries', description: 'All of them', runner: 'flow', every: 'week', day: 1, time: '09:00' },
    when: 'Every Monday, 9:00', last: null, last_task: null, trouble: null, broken: false, paused: false,
  }],
  once: [{ task: 't4', title: 'Clean up', when: 'tomorrow 9:00' }],
  resume_on_reset: false,
};

function Page() {
  return screenFor(useRoute());
}

function open(hash: string, routes: Record<string, Route> = {}) {
  const sent = gateway({
    'GET /api/board': sample.board,
    'GET /api/projects': rows,
    'GET /api/projects/p1': page,
    'GET /api/projects/p1/chats': [sample.chatRow],
    'GET /api/projects/p1/memory': memory,
    'GET /api/projects/p1/pulls': pulls,
    'GET /api/projects/p1/planned': planned,
    'GET /api/new-task': sample.newTaskChoices,
    'POST /api/projects/p1/change': { task: null, warning: null },
    ...routes,
  });
  location.hash = hash;
  draw(<Page />);
  return () => sent.filter((call) => call.path.endsWith('/change')).map((call) => call.body as { key: string; confirmed: boolean; change: unknown });
}

const press = async (name: string | RegExp) => fireEvent.click(await screen.findByRole('button', { name }));
const yes = async (name: string) => {
  await act(() => new Promise((resolve) => setTimeout(resolve, ARM_MS + 50)));
  fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name }));
};

beforeEach(() => act(() => tell(null)));

describe('the projects', () => {
  it('are in the bar in place of the chats, and say what waits', async () => {
    open('#/projects');
    const shop = await screen.findByRole('link', { name: /Shop/ });
    expect(shop.getAttribute('href')).toBe('#/projects/p1');
    within(shop).getByText('A chat waits for your answer');
    const tabs = within(screen.getByRole('navigation')).getAllByRole('link');
    expect(tabs.map((tab) => tab.getAttribute('href'))).toEqual(['#/', '#/projects', '#/accounts']);
  });

  it('are where an old address of the chats leads', async () => {
    open('#/chats');
    await screen.findByRole('heading', { name: 'Projects' });
  });

  it('show what waits, and lead to it', async () => {
    open('#/projects/p1');
    expect((await screen.findByRole('link', { name: /Pay by card/ })).getAttribute('href')).toBe('#/tasks/t1');
    expect(screen.getByRole('link', { name: /The agents learned/ }).getAttribute('href')).toBe('#/projects/p1/memory');
    screen.getByRole('link', { name: /^Memory.*1 to see/ });
  });

  it('hold their chats, and open a new one for themselves', async () => {
    open('#/projects/p1/chats');
    await screen.findByText('About the build');
    expect(screen.getByRole('link', { name: 'New chat' }).getAttribute('href')).toBe('#/chats/new/p1');
  });
});

describe('the memory', () => {
  it('keeps a fact, or takes back a refusal', async () => {
    const changes = open('#/projects/p1/memory');
    await press('Do not keep');
    await press('Undo');
    await waitFor(() => expect(changes()).toHaveLength(2));
    await waitFor(() => expect(screen.getByRole('button', { name: 'Keep' })).toHaveProperty('disabled', false));
    await press('Keep');
    await waitFor(() => expect(changes()).toHaveLength(3));
    expect(changes().map(({ change }) => change)).toEqual([
      { what: 'refuse_proposal', id: 'f1' },
      { what: 'restore_proposal', id: 'f1' },
      { what: 'keep_proposal', id: 'f1', text: null },
    ]);
  });

  it('sends a fact whose answer was lost with the same key, and keeps the words', async () => {
    const changes = open('#/projects/p1/memory', { 'POST /api/projects/p1/change': 'offline' });
    await press('Add a fact');
    fireEvent.change(await screen.findByRole('textbox'), { target: { value: 'One idea' } });
    await press('Save');
    await waitFor(() => expect(changes()).toHaveLength(1));
    expect((screen.getByRole('textbox') as HTMLTextAreaElement).value).toBe('One idea');
  });

  it('removes a fact only after a yes', async () => {
    const changes = open('#/projects/p1/memory');
    await press('Remove this fact');
    await screen.findByRole('dialog', { name: 'Remove this fact?' });
    expect(changes()).toEqual([]);
    await yes('Delete');
    await waitFor(() => expect(changes().map(({ change }) => change)).toEqual([{ what: 'remove_fact', id: 'k1' }]));
  });
});

it('asks before an agent repairs a pull request, and warns about a stranger', async () => {
  const changes = open('#/projects/p1/pulls');
  await screen.findByText('This person may not write here.');
  await press('Have the agent fix it');
  expect(changes()).toEqual([]);
  await yes('Have it fixed');
  await waitFor(() => expect(changes()).toHaveLength(1));
  expect(changes()[0]).toMatchObject({ confirmed: true, change: { what: 'repair', url: 'https://github.com/a/b/pull/1' } });
});

describe('what is planned', () => {
  it('leads to the start of a task planned once', async () => {
    open('#/projects/p1/planned');
    expect((await screen.findByRole('link', { name: /Clean up/ })).getAttribute('href')).toBe('#/tasks/t4/plan');
  });

  it('changes a task that comes back', async () => {
    const changes = open('#/projects/p1/planned');
    await press('Actions on “Update the libraries”');
    await press('Change');
    expect(location.hash).toBe('#/projects/p1/planned/r1');
    fireEvent.change(await screen.findByLabelText('When'), { target: { value: 'month' } });
    fireEvent.change(screen.getByLabelText('Which day'), { target: { value: '31' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(changes()).toHaveLength(1));
    expect(changes()[0]!.change).toMatchObject({ what: 'save_repeat', id: 'r1', fields: { every: 'month', day: 31, time: '09:00', description: 'All of them' } });
    await waitFor(() => expect(location.hash).toBe('#/projects/p1/planned'));
  });

  it('asks before it launches what acts outside', async () => {
    let asked = 0;
    const refusal = [409, { error: { code: 'confirmation_required', message: 'It pushes.', answered: null } }];
    const changes = open('#/projects/p1/planned', { 'POST /api/projects/p1/change': () => (asked++ === 0 ? refusal : { task: 't9', warning: null }) });
    await press('Actions on “Update the libraries”');
    await press('Launch now');
    await screen.findByText('It pushes.');
    await yes('Yes, start');
    await waitFor(() => expect(location.hash).toBe('#/tasks/t9'));
    expect(changes().map(({ confirmed }) => confirmed)).toEqual([false, true]);
  });
});
