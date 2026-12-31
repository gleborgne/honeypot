// What is done with a conversation besides writing to it: the menu of an agent, a message that
// waits, a proposal, an account without credit, the request of a task, the menu of a chat.

import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it } from 'vitest';
import type { AgentPageView } from '../api/types/AgentPageView';
import type { CreditView } from '../api/types/CreditView';
import type { ThreadBlock } from '../api/types/ThreadBlock';
import { screenFor } from '../app';
import { useRoute } from '../state/router';
import { tell, told } from '../state/told';
import { ARM_MS } from '../ui/sheet';
import { draw, gateway, type Route } from './gateway';
import * as sample from './samples';

const BUILDER = '/api/tasks/t1/agents/run-a/builder';
const working = sample.task.crew[0]!.agents[0]!;
const waits: ThreadBlock = {
  type: 'mine',
  id: 'm',
  stamp: '10:06',
  text: 'Keep the cache',
  images: [],
  waiting: true,
  unread: { message: 'm7', agent: null, text: 'Keep the cache', can_send_now: true },
};
const agent: AgentPageView = {
  agent: working,
  crew: [working],
  circles: null,
  session: { ...sample.session, can_stop: true },
  thread: { ...sample.thread, blocks: [waits] },
};
const engine = {
  models: [
    { id: 'opus', name: 'Opus', on: true },
    { id: 'sonnet', name: 'Sonnet', on: false },
  ],
  efforts: [{ id: 'low', name: 'low', on: false }],
  note: null,
};
const credit: CreditView = {
  quota: 'claude',
  title: 'Claude has no credit left: back today 14:30.',
  help: 'Your work is kept.',
  can_retry: true,
  others: [
    { quota: 'claude/pro', name: 'Claude · Pro', level: '28 % used', ready: true },
    { quota: 'claude/old', name: 'Claude · Old', level: 'Signed out', ready: false },
  ],
};

function Page() {
  return screenFor(useRoute());
}

function open(hash: string, routes: Record<string, Route> = {}) {
  const sent = gateway({
    'GET /api/board': sample.board,
    'GET /api/tasks/t1': sample.task,
    [`GET ${BUILDER}`]: agent,
    [`GET ${BUILDER}/engine`]: engine,
    'GET /api/projects/p1/chats': [{ ...sample.chatRow, waiting: false }],
    'GET /api/chats/c1': sample.chat,
    'GET /api/chats/c1/engine': engine,
    ...routes,
  });
  location.hash = hash;
  draw(<Page />);
  return () => sent.filter((call) => call.method === 'POST' && !call.path.endsWith('/opened')).map((call) => [call.path, call.body]);
}

const press = async (name: string | RegExp) => fireEvent.click(await screen.findByRole('button', { name }));

beforeEach(() => act(() => tell(null)));

describe('the menu of an agent', () => {
  it('changes its model, only for another one', async () => {
    const posted = open('#/tasks/t1/agents/run-a/builder');
    await press('Actions on this agent');
    const menu = within(await screen.findByRole('dialog', { name: 'builder' }));
    expect(menu.getByRole('button', { name: 'Rights' })).toHaveProperty('disabled', true);
    fireEvent.click(menu.getByRole('button', { name: 'Model' }));
    fireEvent.click(await screen.findByRole('button', { name: 'Opus' }));
    expect(posted()).toEqual([]);
    await press('Actions on this agent');
    await press('Model');
    await press('Sonnet');
    await waitFor(() => expect(posted()).toEqual([[`${BUILDER}/engine`, { model: 'sonnet', effort: null }]]));
    expect(told.get()?.text).toBe('Model chosen: Sonnet');
  });

  it('renames it, and keeps the name written when it does not go', async () => {
    const posted = open('#/tasks/t1/agents/run-a/builder', { [`POST ${BUILDER}/name`]: 'offline' });
    await press('Actions on this agent');
    await press('Rename the agent');
    const field = await screen.findByLabelText('Name of the agent');
    fireEvent.change(field, { target: { value: ' Screens ' } });
    await press('Save');
    await waitFor(() => expect(told.get()?.failed).toBe(true));
    expect(posted()).toEqual([[`${BUILDER}/name`, { name: 'Screens' }]]);
    expect((screen.getByLabelText('Name of the agent') as HTMLInputElement).value).toBe(' Screens ');
  });

  it('stops what runs, and offers it only then', async () => {
    const posted = open('#/tasks/t1/agents/run-a/builder');
    await press('Actions on this agent');
    await press('Stop what it does');
    await waitFor(() => expect(posted()[0]?.[0]).toBe(`${BUILDER}/stop`));
  });

  it('hides what this agent cannot do', async () => {
    const session = { model: 'gpt-5', effort: null, rights: null, can_change_model: false, can_change_effort: false, can_stop: false };
    open('#/tasks/t1/agents/run-a/builder', { [`GET ${BUILDER}`]: { ...agent, session } });
    await press('Actions on this agent');
    await screen.findByRole('button', { name: 'Rename the agent' });
    for (const name of ['Model', 'Effort', 'Rights', 'Stop what it does']) expect(screen.queryByRole('button', { name })).toBeNull();
  });
});

describe('a message not read yet', () => {
  it('is changed, taken back or given at once', async () => {
    const posted = open('#/tasks/t1/agents/run-a/builder');
    const card = within(await screen.findByRole('region', { name: 'Not read by the agent yet' }));
    fireEvent.click(card.getByRole('button', { name: 'Edit' }));
    fireEvent.change(await screen.findByLabelText('Your message'), { target: { value: 'Keep both' } });
    await press('Save');
    await waitFor(() => expect(posted()).toEqual([[`${BUILDER}/messages/m7/edit`, { text: 'Keep both' }]]));
    await press('Send now');
    await waitFor(() => expect(posted()).toHaveLength(2));
    await waitFor(() => expect(screen.getByRole('button', { name: 'Take back' })).toHaveProperty('disabled', false));
    await press('Take back');
    await waitFor(() => expect(posted().map(([path]) => path).slice(1)).toEqual([`${BUILDER}/messages/m7/now`, `${BUILDER}/messages/m7/remove`]));
  });

  it('goes to its agent from the conversation of the task', async () => {
    const block = { ...waits, unread: { ...waits.unread!, agent: { execution: 'run-a', agent: 'builder' }, can_send_now: false } };
    const posted = open('#/tasks/t1/thread', { 'GET /api/tasks/t1/thread': { ...sample.thread, blocks: [block] } });
    await press('Take back');
    await waitFor(() => expect(posted()[0]?.[0]).toBe(`${BUILDER}/messages/m7/remove`));
    expect(screen.queryByRole('button', { name: 'Send now' })).toBeNull();
  });
});

describe('a proposal', () => {
  const block: ThreadBlock = { type: 'proposal', id: 'p', proposal: 'prop-1', title: 'Search reloads the page', state: 'open', task: null };
  const thread = (over: object = {}) => ({ 'GET /api/tasks/t1/thread': { ...sample.thread, blocks: [{ ...block, ...over }] } });
  const made = {
    'POST /api/proposals/prop-1/accept': { id: 't9', warning: null },
    'GET /api/tasks/t9': { ...sample.task, id: 't9', execution: null, can_start: true },
    'GET /api/tasks/t9/runners': sample.newTaskChoices.projects[0]!.runners,
  };

  it('is created and opens on who does it, one time', async () => {
    open('#/tasks/t1/thread', { ...thread(), ...made });
    await press('Create and start');
    await waitFor(() => expect(location.hash).toBe('#/tasks/t9'));
    await screen.findByRole('dialog', { name: 'Who takes it?' });
    await screen.findByText('Build and review');
    await press('Cancel');
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('is only created, with a way to open it', async () => {
    open('#/tasks/t1/thread', { ...thread(), ...made });
    await press('Create');
    await waitFor(() => expect(told.get()?.label).toBe('Open'));
    expect(location.hash).toBe('#/tasks/t1/thread');
  });

  it('is left aside, and says what became of it', async () => {
    const posted = open('#/tasks/t1/thread', thread());
    await press('Ignore');
    await waitFor(() => expect(posted()[0]?.[0]).toBe('/api/proposals/prop-1/dismiss'));
  });

  it('leads to its task once accepted', async () => {
    open('#/tasks/t1/thread', thread({ state: 'accepted', task: 't9' }));
    expect((await screen.findByRole('link', { name: 'Open the created task' })).getAttribute('href')).toBe('#/tasks/t9');
    expect(screen.queryByRole('button', { name: 'Create' })).toBeNull();
  });
});

describe('a task without credit', () => {
  it('goes on with an account that has some', async () => {
    const posted = open('#/tasks/t1', { 'GET /api/tasks/t1': { ...sample.task, credit } });
    await press('Try again or change account');
    const sheet = within(await screen.findByRole('dialog'));
    sheet.getByText('28 % used');
    expect(sheet.getByRole('button', { name: 'Go on with Claude · Old' })).toHaveProperty('disabled', true);
    fireEvent.click(sheet.getByRole('button', { name: 'Go on with Claude · Pro' }));
    await waitFor(() => expect(posted()).toEqual([['/api/tasks/t1/credit', { quota: 'claude', to: 'claude/pro' }]]));
  });

  it('is tried again from its menu', async () => {
    const posted = open('#/tasks/t1/file', { 'GET /api/tasks/t1': { ...sample.task, credit } });
    await press('Other actions');
    await press('Try again or change account');
    await press('Try again');
    await waitFor(() => expect(posted()).toEqual([['/api/tasks/t1/credit', { quota: 'claude', to: null }]]));
  });
});

describe('the request of a task', () => {
  const request = { title: 'Pricing', text: 'A clearer page.', files: [{ name: 'capture-1.png', url: '/api/images/task/t1/capture-1.png' }], links: [
    { kind: 'project', id: 'p1', name: 'Front', linked: true },
    { kind: 'project', id: 'p2', name: 'Back', linked: false },
    { kind: 'group', id: 'p2', name: 'Shop', linked: false },
  ], seen: 's1' };

  it('is changed, a file taken away, then the file tab is back', async () => {
    const posted = open('#/tasks/t1/request', { 'GET /api/tasks/t1/request': request });
    fireEvent.change(await screen.findByLabelText('Title'), { target: { value: 'New pricing' } });
    fireEvent.change(screen.getByLabelText('What to do'), { target: { value: 'Three plans.' } });
    await press('Remove capture-1.png');
    await press('Save');
    await waitFor(() => expect(location.hash).toBe('#/tasks/t1/file'));
    expect(posted()).toEqual([
      ['/api/tasks/t1/request', { key: expect.any(String), title: 'New pricing', text: 'Three plans.', removed: ['capture-1.png'], images: [], links: null, seen: 's1' }],
    ]);
  });

  it('is linked to other projects', async () => {
    const posted = open('#/tasks/t1/request', { 'GET /api/tasks/t1/request': request });
    const add = (value: string) => fireEvent.change(screen.getByLabelText('Link a project or a group…'), { target: { value } });
    await screen.findByText('Front');
    add('group/p2');
    add('project/p2');
    await press('Unlink “Front”');
    await press('Save');
    await waitFor(() => expect(posted()).toHaveLength(1));
    expect(posted()[0]?.[1]).toMatchObject({ links: [{ kind: 'group', id: 'p2' }, { kind: 'project', id: 'p2' }] });
  });

  it('keeps the words when the PC says that it changed', async () => {
    const refusal = [409, { error: { code: 'request_changed', message: 'It changed meanwhile.', answered: null } }];
    open('#/tasks/t1/request', { 'GET /api/tasks/t1/request': request, 'POST /api/tasks/t1/request': refusal });
    fireEvent.change(await screen.findByLabelText('What to do'), { target: { value: 'Mine' } });
    await press('Save');
    await screen.findByText('It changed meanwhile.');
    expect((screen.getByLabelText('What to do') as HTMLTextAreaElement).value).toBe('Mine');
  });

  it('is reached from the file of the task', async () => {
    open('#/tasks/t1/file');
    expect((await screen.findByRole('link', { name: 'Edit' })).getAttribute('href')).toBe('#/tasks/t1/request');
  });
});

describe('the menu of a chat', () => {
  it('starts another one like it', async () => {
    const posted = open('#/projects/p1/chats', { 'POST /api/chats/c1/afresh': { id: 'c2', warning: null } });
    await press('Actions on “About the build”');
    await press('Start afresh');
    await waitFor(() => expect(location.hash).toBe('#/chats/c2'));
    expect(posted()[0]?.[0]).toBe('/api/chats/c1/afresh');
  });

  it('is deleted only after a yes, and its page is left', async () => {
    const posted = open('#/chats/c1');
    await press('Actions on this chat');
    await press('Delete the chat');
    await press('Keep');
    expect(posted()).toEqual([]);
    await press('Actions on this chat');
    await press('Delete the chat');
    await act(() => new Promise((resolve) => setTimeout(resolve, ARM_MS + 50)));
    await press('Delete');
    await waitFor(() => expect(location.hash).toBe('#/projects/p1/chats'));
    expect(posted()).toEqual([['/api/chats/c1/delete', { confirmed: true }]]);
  });

  it('changes its model', async () => {
    const posted = open('#/projects/p1/chats');
    await press('Actions on “About the build”');
    await press('Change the model');
    await press('Sonnet');
    await waitFor(() => expect(posted()).toEqual([['/api/chats/c1/engine', { model: 'sonnet', effort: null }]]));
  });
});
