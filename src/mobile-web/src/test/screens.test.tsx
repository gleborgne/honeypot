// Each screen with sample data.

import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { App, screenFor } from '../app';
import { parseRoute } from '../state/router';
import { connection } from '../state/connection';
import { ARM_MS } from '../ui/sheet';
import { draw, gateway, type Route } from './gateway';
import * as sample from './samples';

const routes: Record<string, Route> = {
  'GET /api/board': sample.board,
  'GET /api/requests/r1': sample.permission,
  'GET /api/requests/r2': sample.question,
  'GET /api/requests/r3': sample.review,
  'GET /api/requests/r3/diff': sample.diff,
  'GET /api/requests/r4': sample.plan,
  'GET /api/tasks/t1': sample.task,
  'GET /api/tasks/t1/thread': sample.thread,
  'GET /api/tasks/t1/diff': sample.diff,
  'GET /api/tasks/t1/documents/plan.md': { ...sample.document, text: '# Steps' },
  'GET /api/accounts': sample.accounts,
  'GET /api/projects/p1/chats': [sample.chatRow],
  'GET /api/chats/c1': sample.chat,
  'GET /api/new-task': sample.newTaskChoices,
  'GET /api/tasks/t1/runners': sample.newTaskChoices.projects[0]!.runners,
  'GET /api/session': { device_name: 'iPhone', secure: false, version: '0.2.0' },
};

function open(hash: string, over: Record<string, Route> = {}) {
  const sent = gateway({ ...routes, ...over });
  draw(screenFor(parseRoute(hash)));
  return sent;
}

const button = (name: string | RegExp) => screen.getByRole<HTMLButtonElement>('button', { name });
const writes = (sent: ReturnType<typeof gateway>) => sent.filter((call) => call.method === 'POST' && !/\/(opened|present)$/.test(call.path));

describe('screens', () => {
  it('draws the board with the digest and what waits', async () => {
    open('#/');
    await screen.findByRole('heading', { name: sample.board.title });
    screen.getByText('Since this morning');
    screen.getByText('Allow the agent to delete a folder?');
    screen.getByText('and 1 other request');
    screen.getByText('1 of 4 done, +1 step');
    expect(screen.getByRole('link', { name: /Handle all/ }).getAttribute('href')).toBe('#/requests/r1');
  });

  it('says the board is empty', async () => {
    open('#/', { 'GET /api/board': { ...sample.board, digest: null, turns: [], requests: [], groups: [] } });
    await screen.findByText('Nothing yet');
  });

  it('says the PC does not answer, keeps what was read and disables writes', async () => {
    open('#/requests/r1');
    await screen.findByText('Deletes files');
    act(() => connection.set({ online: false, lastSeen: Date.now() }));
    screen.getByText(/^HoneyPot no longer answers/);
    screen.getByText('Deletes files');
    expect(button('Allow').disabled).toBe(true);
  });

  it('confirms a risky permission, safe choice first, and ignores a double tap', async () => {
    const sent = open('#/requests/r1');
    await screen.findByText('Deletes files');
    vi.useFakeTimers();
    fireEvent.click(button('Allow'));
    const sheet = screen.getByRole('dialog', { name: 'You cannot undo this' });
    expect(sheet.querySelector('.command')?.textContent).toBe('rm -rf dist');
    expect(document.activeElement).toBe(button("Don't allow"));
    fireEvent.click(button('Yes, allow once'));
    expect(writes(sent)).toEqual([]);
    act(() => vi.advanceTimersByTime(ARM_MS));
    vi.useRealTimers();
    fireEvent.click(button('Yes, allow once'));
    await screen.findByText('Allowed, this time only.');
    expect(writes(sent)).toEqual([
      { method: 'POST', path: '/api/requests/r1/answer', body: { kind: 'allow', text: null, seen: null, confirmed: true } },
    ]);
  });

  it('says who answered elsewhere', async () => {
    const answered = { code: 'already_answered', message: 'Answered', answered: { sentence: 'Answered on the PC at 10:40.' } };
    open('#/requests/r2', { 'POST /api/requests/r2/answer': [409, { error: answered }] });
    fireEvent.click(await screen.findByLabelText('Yearly'));
    fireEvent.click(button('Send the answer'));
    await screen.findByText('Answered on the PC at 10:40.');
    screen.getByText('Your answer from here was not sent.');
  });

  it('answers a question with a picked option or with own words', async () => {
    const sent = open('#/requests/r2');
    fireEvent.click(await screen.findByLabelText('Yearly'));
    fireEvent.click(button('Send the answer'));
    await screen.findByText('Answer sent.');
    expect(writes(sent)[0]?.body).toMatchObject({ kind: 'reply', text: 'Yearly' });
  });

  it('draws a review and asks for a message before requesting changes', async () => {
    const sent = open('#/requests/r3');
    await screen.findByText('The reviewer approves');
    screen.getByText('4 files changed');
    vi.useFakeTimers({ toFake: ['Date'] });
    fireEvent.click(button('Ask for changes'));
    screen.getByText('Write your message first.');
    expect(writes(sent)).toEqual([]);
    vi.setSystemTime(Date.now() + ARM_MS);
    fireEvent.click(button('Cancel'));
    fireEvent.click(button('Approve'));
    await screen.findByText('Approved.');
    expect(writes(sent)[0]?.body).toMatchObject({ seen: 'abc123' });
  });

  it('draws a plan', async () => {
    open('#/requests/r4');
    await screen.findByText('Write the page');
    screen.getByText('It loads fast');
  });

  it('draws a thread, and keeps the text of a send that failed', async () => {
    let down = true;
    const sent = open('#/tasks/t1/thread', { 'POST /api/tasks/t1/messages': () => (down ? 'offline' : undefined) });
    await screen.findByText('I am on it.');
    screen.getByText('10:06 · not read yet');
    const field = screen.getByRole<HTMLTextAreaElement>('textbox', { name: 'Write to this task' });
    fireEvent.change(field, { target: { value: 'Faster' } });
    fireEvent.click(button('Send'));
    await screen.findByRole('alert');
    expect(field.value).toBe('Faster');
    down = false;
    act(() => connection.set({ online: true, lastSeen: 1 }));
    fireEvent.click(button('Try again'));
    await waitFor(() => expect(field.value).toBe(''));
    const [first, second] = writes(sent);
    expect(second?.body).toEqual(first?.body);
  });

  it('draws where a task stands, and ends it after a yes only', async () => {
    const sent = open('#/tasks/t1/progress');
    await screen.findByText('Writing CSS, 2 min');
    fireEvent.click(button('Other actions'));
    fireEvent.click(button('End the task'));
    screen.getByRole('dialog', { name: 'End this task?' });
    fireEvent.click(button('Keep the task'));
    expect(writes(sent)).toEqual([]);

    fireEvent.click(button('Other actions'));
    vi.useFakeTimers();
    fireEvent.click(button('End the task'));
    act(() => vi.advanceTimersByTime(ARM_MS));
    vi.useRealTimers();
    const sheet = screen.getByRole('dialog', { name: 'End this task?' });
    fireEvent.click(within(sheet).getByRole('button', { name: 'Yes, end the task' }));
    await waitFor(() => expect(writes(sent)).toHaveLength(1));
    expect(writes(sent)[0]?.body).toEqual({ action: 'cancel', confirmed: true, execution: 'run-a' });
  });

  it('confirms a request for changes that ends the run, and sends the words with the yes', async () => {
    const confirm = { title: 'This ends the run', text: 'Nothing is kept going.', button: 'Yes, ask for changes' };
    const ending = { ...sample.review, choices: sample.review.choices.map((c) => (c.needs_text ? { ...c, confirm } : c)) };
    const sent = open('#/requests/r3', { 'GET /api/requests/r3': ending });
    await screen.findByText('The reviewer approves');
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Keep the old page' } });
    vi.useFakeTimers();
    fireEvent.click(button('Ask for changes'));
    screen.getByRole('dialog', { name: 'This ends the run' });
    expect(writes(sent)).toEqual([]);
    act(() => vi.advanceTimersByTime(ARM_MS));
    vi.useRealTimers();
    fireEvent.click(button('Yes, ask for changes'));
    await waitFor(() => expect(writes(sent)).toHaveLength(1));
    expect(writes(sent)[0]?.body).toMatchObject({ kind: 'request_changes', text: 'Keep the old page', confirmed: true });
  });

  it('starts a task with a runner of its project', async () => {
    const sent = open('#/tasks/t1/progress');
    await screen.findByText('Writing CSS, 2 min');
    fireEvent.click(button('Other actions'));
    fireEvent.click(button('Start again'));
    fireEvent.click(await screen.findByRole('button', { name: /Build and review/ }));
    await waitFor(() => expect(writes(sent)[0]?.body).toMatchObject({ runner: 'flow' }));
  });

  it('draws a document and the changes', async () => {
    open('#/tasks/t1/documents/plan.md');
    await screen.findByRole('heading', { name: 'Steps' });
  });

  it('draws the diff', async () => {
    open('#/tasks/t1/diff');
    await screen.findByText('src/price.ts');
    screen.getByText('The rest is on the PC.');
  });

  it('lists the chats of a project', async () => {
    open('#/projects/p1/chats');
    await screen.findByText('About the build');
    screen.getByText('Waits for your answer');
  });

  it('shows what is used of every subscription', async () => {
    open('#/accounts');
    const claude = within((await screen.findByRole('heading', { name: 'Claude' })).closest('section')!);
    claude.getByText('100% used');
    expect(claude.queryByText(/left/)).toBeNull();
    claude.getByText(/resets today 14:30/);
    // An unknown level has no bar: an empty one would say that nothing is used.
    expect([...claude.getByRole('list').querySelectorAll('.ac-bar')]).toHaveLength(1);
    screen.getByText('This account gives no limit.');
    const tabs = within(screen.getByRole('navigation')).getAllByRole('link');
    expect(tabs.map((tab) => tab.getAttribute('href'))).toEqual(['#/', '#/projects', '#/accounts']);
    expect(tabs[2]!.getAttribute('aria-current')).toBe('page');
  });

  it('says when the PC has no account', async () => {
    open('#/accounts', { 'GET /api/accounts': [] });
    await screen.findByText('No subscription yet');
  });

  it('answers a permission inside a chat', async () => {
    const sent = open('#/chats/c1');
    fireEvent.click(await screen.findByRole('button', { name: 'Allow' }));
    await waitFor(() => expect(writes(sent)[0]?.path).toBe('/api/chats/c1/requests/p1/answer'));
  });

  it('creates a task and starts it', async () => {
    const sent = open('#/new', { 'POST /api/tasks': { id: 't9', warning: null } });
    await screen.findByRole('combobox', { name: 'Project' });
    expect(button('Create and start').disabled).toBe(true);
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Add a footer' } });
    fireEvent.click(button('Create and start'));
    await waitFor(() => expect(location.hash).toBe('#/tasks/t9'));
    expect(writes(sent)[0]?.body).toMatchObject({ text: 'Add a footer', project: 'p1', start: 'flow', images: [] });
  });

  it('starts a chat', async () => {
    const sent = open('#/chats/new', { 'POST /api/chats': { id: 'c9', warning: null } });
    await screen.findByRole('combobox');
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Why is it slow?' } });
    fireEvent.click(button('Start the chat'));
    await waitFor(() => expect(location.hash).toBe('#/chats/c9'));
    expect(writes(sent)[0]?.body).toMatchObject({ project: 'p1', message: { text: 'Why is it slow?' } });
  });

  it('forgets the phone after a yes', async () => {
    open('#/settings');
    await screen.findByText('This phone: iPhone');
    fireEvent.click(button('Forget this phone'));
    screen.getByRole('dialog', { name: 'Forget this phone?' });
  });

  it('speaks French', async () => {
    gateway(routes);
    draw(screenFor(parseRoute('#/')), 'fr');
    await screen.findByRole('link', { name: /Tout traiter/ });
    screen.getByRole('link', { name: /Projets/ });
  });
});

describe('pairing', () => {
  const unpaired = [401, { error: { code: 'not_paired', message: 'Not paired', answered: null } }];
  const expired = [403, { error: { code: 'pairing_closed', message: 'Closed', answered: null } }];
  const wrong = [403, { error: { code: 'bad_code', message: 'This code is not the right one.', answered: null } }];

  it('pairs with the typed code, and says when it expired', async () => {
    const sent = gateway({ 'GET /api/session': unpaired, 'POST /api/pair': expired });
    draw(<App />);
    const code = await screen.findByLabelText<HTMLInputElement>('Code from the PC');
    fireEvent.change(code, { target: { value: '123456' } });
    expect(code.value).toBe('123 456');
    fireEvent.click(button('Pair'));
    await screen.findByText('This code has expired or was already used.');
    expect(writes(sent)[0]?.body).toMatchObject({ code: '123456' });
    fireEvent.click(button('Type another code'));
    expect(code.value).toBe('');
  });

  it('keeps a mistyped code on screen to be corrected', async () => {
    gateway({ 'GET /api/session': unpaired, 'POST /api/pair': wrong });
    draw(<App />);
    const code = await screen.findByLabelText<HTMLInputElement>('Code from the PC');
    fireEvent.change(code, { target: { value: '123456' } });
    fireEvent.click(button('Pair'));
    await screen.findByText('This code is not the right one.');
    expect(code.value).toBe('123 456');
    button('Pair');
  });

  it('tells a paired phone that lost its access', async () => {
    localStorage.setItem('hp.paired', '1');
    gateway({ 'GET /api/session': unpaired });
    draw(<App />);
    await screen.findByText('This phone no longer has access');
  });
});
