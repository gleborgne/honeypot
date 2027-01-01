// Reading what was done: the logbook, the questions, a document and its passages, the story.

import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { DocumentView } from '../api/types/DocumentView';
import type { ReactBody } from '../api/types/ReactBody';
import type { TaskView } from '../api/types/TaskView';
import { screenFor } from '../app';
import { connection } from '../state/connection';
import { REST_MS } from '../state/passage';
import { refresh } from '../state/resource';
import { parseRoute } from '../state/router';
import { draw, gateway, type Route, type Sent } from './gateway';
import * as sample from './samples';

const PLAN = '/api/tasks/t1/documents/plan.md';
const ANSWERS = '/api/tasks/t1/answers';
const kept = { document: 'plan.md', question: 'q1', option: 'keep', mark: 'mark-1' };

const told: TaskView = {
  ...sample.task,
  questions: [sample.asked],
  standing: {
    title: 'Where it stands',
    when: 'at 10:24',
    text: 'The menu works with the **keyboard**.',
    document: null,
    author: 'Written by the concierge',
    facts: [
      { kind: 'files', text: '23 files in the task', document: null, changes: true },
      { kind: 'document', text: 'The plan, version 2', document: { name: 'plan.md', version: 2 }, changes: false },
      { kind: 'tests_failed', text: '3 tests fail of 212', document: null, changes: false },
    ],
    before: 'Before, at 9:10: the menu is drawn.',
  },
  logbook: sample.logbook,
};

const routes: Record<string, Route> = {
  'GET /api/board': { ...sample.board, since: { ...sample.board.since, story: 'What happened?' } },
  'GET /api/tasks/t1': told,
  'GET /api/tasks/t1/thread': sample.thread,
  [`GET ${PLAN}`]: sample.document,
  [`GET ${PLAN}/versions/1`]: sample.oldDocument,
  [`GET ${PLAN}/compare/1`]: sample.compared,
  [`POST ${PLAN}/explain/1`]: { version: 2, detail: 'Written by the concierge. 1 passage changed.', text: 'The reader comes first.' },
  [`POST ${PLAN}/react`]: sample.reacted,
  'POST /api/story': { text: 'The menu [is done](#/tasks/t2).', author: 'Written by the concierge', again: 'Write it again', close: 'Close' },
  'GET /api/session': { device_name: 'iPhone', secure: false, version: '0.2.0' },
};

function open(hash: string, over: Record<string, Route> = {}) {
  const sent = gateway({ ...routes, ...over });
  location.hash = hash;
  return { sent, view: draw(screenFor(parseRoute(hash))) };
}

const button = (name: string | RegExp) => screen.getByRole<HTMLButtonElement>('button', { name });
const link = (name: string | RegExp) => screen.getByRole('link', { name }).getAttribute('href');
const posts = (sent: Sent[], path: string) => sent.filter((call) => call.method === 'POST' && call.path === path);
const sheet = () => within(screen.getByRole('dialog'));

/** What a finger does: the text is selected, then left alone. */
async function choose(text: string) {
  const node = (await screen.findByText(text)).firstChild!;
  await act(async () => {
    getSelection()!.selectAllChildren(node.parentNode!);
    document.dispatchEvent(new Event('selectionchange'));
    await new Promise((resolve) => setTimeout(resolve, REST_MS + 50));
  });
}

afterEach(() => {
  getSelection()?.removeAllRanges();
  vi.useRealTimers();
});

describe('what a task did', () => {
  it('says where it stands, with facts that open what they are about', async () => {
    open('#/tasks/t1');
    await screen.findByText('Written by the concierge');
    screen.getByText('keyboard');
    screen.getByText('Before, at 9:10: the menu is drawn.');
    expect(link('23 files in the task')).toBe('#/tasks/t1/diff');
    expect(link('The plan, version 2')).toBe('#/tasks/t1/documents/plan.md/versions/2');
    expect(screen.getByText('3 tests fail of 212').closest('a')).toBeNull();
    // Said once: the shorter sentence of the glance gives way.
    expect(screen.queryByText('The page loads.')).toBeNull();
  });

  it('shows the last batch whole, and unfolds the others', async () => {
    open('#/tasks/t1/file');
    await screen.findByRole('heading', { name: 'Batch 2: the menu' });
    screen.getByText('The menu answers the keyboard.');
    const older = screen.getByText('Batch 1: the plan').closest('details')!;
    expect(older.open).toBe(false);
    within(older).getByText('The plan is ready.');
    older.open = true;
    fireEvent(older, new Event('toggle'));
    await waitFor(() => expect(within(older).queryByText('The plan is ready.')).toBeNull());
    within(older).getByText('Keep Alt + M?');
  });

  it('shows the last report once, before the review it is for', async () => {
    const report = {
      document: 'bilan', title: 'Menu', when: '10:24', unread: true, text: 'The menu is done.',
      attention: 'The colours.', changed: '2 files changed since', first: true,
    };
    const standing = { ...told.standing!, text: 'The whole report.', document: { name: 'bilan', title: 'Read it' } };
    const task = { ...told, questions: [], standing, latest_report: report };
    open('#/tasks/t1', { 'GET /api/tasks/t1': task });
    const read = await screen.findByRole('link', { name: 'Read the report' });
    expect(read.getAttribute('href')).toBe('#/tasks/t1/documents/bilan');
    expect(read.className).toContain('btn-primary');
    screen.getByText('Not read yet · 2 files changed since');
    expect(document.querySelector('.gl-list > section')!.textContent).toContain('The menu is done.');
    expect(screen.queryByText('The whole report.')).toBeNull();
    screen.getByText('23 files in the task');
  });

  it('says what a failed run gave', async () => {
    const result = {
      title: 'Failed',
      text: 'The tests step failed.',
      author: null,
      facts: [],
      failed: true,
      notes: ['The code of before is kept.'],
      document: { name: 'plan.md', version: null },
    };
    open('#/tasks/t1', { 'GET /api/tasks/t1': { ...told, result } });
    await screen.findByRole('heading', { name: 'Failed' });
    screen.getByText('The code of before is kept.');
    expect(link('Read the document')).toBe('#/tasks/t1/documents/plan.md');
  });
});

describe('a question of a document', () => {
  it('is answered with a choice, from the task', async () => {
    const { sent } = open('#/tasks/t1');
    fireEvent.click(await screen.findByRole('radio', { name: /^Keep/ }));
    expect(posts(sent, ANSWERS)).toEqual([]);
    fireEvent.click(button('Send my answer'));
    await screen.findByText('Answers sent to the agent.');
    expect(posts(sent, ANSWERS).map((call) => call.body)).toEqual([{ answers: [kept] }]);
    expect(screen.queryByRole('button', { name: 'Send my answer' })).toBeNull();
  });

  it('leaves with the others, in one sending', async () => {
    const other = { ...sample.asked, id: 'q2', text: 'Which colour?' };
    const last = { ...sample.asked, id: 'q3', text: 'Which size?' };
    const { sent } = open('#/tasks/t1', { 'GET /api/tasks/t1': { ...told, questions: [sample.asked, other, last] } });
    const [first, second] = await screen.findAllByRole('radio', { name: /^Keep/ });
    fireEvent.click(first!);
    fireEvent.click(second!);
    screen.getByText('2 answers ready');
    screen.getByText(/1 question without an answer/);
    fireEvent.click(button('Send my 2 answers'));
    await waitFor(() => expect(posts(sent, ANSWERS).map((call) => call.body)).toEqual([{ answers: [kept, { ...kept, question: 'q2' }] }]));
  });

  it('given before and read by nobody can be sent', async () => {
    const answered = { text: 'You said "Keep"', note: null, change: 'Change', kept: true };
    const { sent } = open('#/tasks/t1', { 'GET /api/tasks/t1': { ...told, questions: [{ ...sample.asked, answered }] } });
    await screen.findByText('1 answer not sent to the agent yet');
    fireEvent.click(button('Send my answer'));
    await waitFor(() => expect(posts(sent, ANSWERS).map((call) => call.body)).toEqual([{ answers: [] }]));
  });

  it('leaves before a message written instead', async () => {
    const { sent } = open('#/tasks/t1');
    fireEvent.click(await screen.findByRole('radio', { name: /^Keep/ }));
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Go on' } });
    fireEvent.click(button('Send'));
    await waitFor(() => expect(posts(sent, '/api/tasks/t1/messages')).toHaveLength(1));
    const paths = sent.map((call) => call.path);
    expect(posts(sent, ANSWERS).map((call) => call.body)).toEqual([{ answers: [kept] }]);
    expect(paths.indexOf(ANSWERS)).toBeLessThan(paths.indexOf('/api/tasks/t1/messages'));
  });

  it('is answered in own words, kept when the sending fails', async () => {
    let fails = true;
    const { sent } = open('#/tasks/t1', {
      [`POST ${ANSWERS}`]: () => (fails ? 'offline' : new Response(null, { status: 204 })),
    });
    fireEvent.click(await screen.findByRole('button', { name: 'Answer another way' }));
    fireEvent.change(sheet().getByRole('textbox'), { target: { value: ' Ask the users ' } });
    fireEvent.click(sheet().getByRole('button', { name: 'Use this answer' }));
    expect(screen.queryByRole('dialog')).toBeNull();
    fireEvent.click(button('Send my answer'));
    await screen.findByRole('alert');
    screen.getByText('Ask the users');
    fails = false;
    act(() => connection.set({ online: true, lastSeen: Date.now() }));
    await waitFor(() => expect(button('Send my answer').disabled).toBe(false));
    fireEvent.click(button('Send my answer'));
    await screen.findByText('Answers sent to the agent.');
    expect(posts(sent, ANSWERS).at(-1)?.body).toEqual({ answers: [{ document: 'plan.md', question: 'q1', text: 'Ask the users', mark: 'mark-1' }] });
  });

  it('can be changed until an agent read the answer', async () => {
    const answered = (change: string | null): TaskView => ({
      ...told,
      questions: [{ ...sample.asked, answered: { text: 'You said "Keep"', note: null, change, kept: false } }],
    });
    const { sent, view } = open('#/tasks/t1', { 'GET /api/tasks/t1': answered('Change') });
    fireEvent.click(await screen.findByRole('button', { name: /^Change/ }));
    fireEvent.click(screen.getByRole('radio', { name: 'Remove' }));
    fireEvent.click(button('Send my answer'));
    await waitFor(() => expect(posts(sent, ANSWERS).map((call) => call.body)).toEqual([{ answers: [{ ...kept, option: 'remove' }] }]));
    await waitFor(() => expect(screen.queryByRole('radio')).toBeNull());
    view.unmount();
    open('#/tasks/t1', { 'GET /api/tasks/t1': answered(null) });
    await screen.findByText('You said "Keep"');
    expect(screen.queryByRole('button', { name: /^Change/ })).toBeNull();
  });

  it('waits for the PC', async () => {
    open('#/tasks/t1');
    fireEvent.click(await screen.findByRole('radio', { name: /^Keep/ }));
    act(() => connection.set({ online: false, lastSeen: Date.now() }));
    expect(button('Send my answer').disabled).toBe(true);
  });
});

describe('a document', () => {
  it('opens on the essential and its questions, and says it was read', async () => {
    const { sent } = open('#/tasks/t1/documents/plan.md');
    await screen.findByText('Six steps.');
    screen.getByText('Dev, at 10:20. The code changed 3 times since.');
    screen.getByText('1 left of 1');
    // The title is at the top of the screen, not twice.
    expect(screen.getAllByText('The plan')).toHaveLength(1);
    expect(link('See the change')).toBe('#/tasks/t1/documents/plan.md/compare/1');
    await waitFor(() => expect(posts(sent, `${PLAN}/read/2`)).toHaveLength(1));
  });

  it('keeps what changed since the last reading, although it is now read', async () => {
    let view: DocumentView = sample.document;
    open('#/tasks/t1/documents/plan.md', { [`GET ${PLAN}`]: () => view });
    await screen.findByText('The reader comes first.');
    view = { ...sample.document, since: null, stale: 'The code changed 4 times since' };
    act(() => refresh());
    await screen.findByText(/changed 4 times/);
    screen.getByText('The reader comes first.');
  });

  it('announces a newer version without moving the text', async () => {
    let view: DocumentView = sample.document;
    const { sent } = open('#/tasks/t1/documents/plan.md', { [`GET ${PLAN}`]: () => view });
    await screen.findByText('A fix can change this page.');
    view = { ...sample.document, version: 3, version_label: 'Version 3', text: 'All is new.' };
    act(() => refresh());
    await screen.findByText('A new version came while you were reading.');
    screen.getByText('A fix can change this page.');
    expect(posts(sent, `${PLAN}/read/3`)).toHaveLength(0);
    fireEvent.click(button('Read the new version'));
    screen.getByText('All is new.');
    await waitFor(() => expect(posts(sent, `${PLAN}/read/3`)).toHaveLength(1));
  });

  it('lists its versions; an old one is only read', async () => {
    const { view } = open('#/tasks/t1/documents/plan.md');
    fireEvent.click(await screen.findByRole('button', { name: 'Version 2' }));
    fireEvent.click(sheet().getByRole('button', { name: /Version 1/ }));
    expect(location.hash).toBe('#/tasks/t1/documents/plan.md/versions/1');
    view.unmount();
    const { sent } = open(location.hash);
    await screen.findByText('You read an old version.');
    expect(link('Go to version 2')).toBe('#/tasks/t1/documents/plan.md');
    expect(screen.queryByRole('button', { name: 'React to a passage' })).toBeNull();
    await choose('The first text.');
    expect(screen.queryByRole('button', { name: /Ask about it/ })).toBeNull();
    expect(sent.filter((call) => call.path.includes('/read/'))).toEqual([]);
  });

  it('never runs the HTML of an agent, nor follows a strange link', async () => {
    const text = '<img src=x onerror="alert(1)"> [bad](javascript:alert(1)) [good](https://example.com/)';
    open('#/tasks/t1/documents/plan.md', { [`GET ${PLAN}`]: { ...sample.document, text } });
    await screen.findByRole('link', { name: 'good' });
    expect(document.querySelector('.doc-text img')).toBeNull();
    expect(screen.queryByRole('link', { name: 'bad' })).toBeNull();
  });

  it('is compared with the last reading, told once by the concierge', async () => {
    const { sent } = open('#/tasks/t1/documents/plan.md/compare/1');
    await screen.findByText('Version 2, compared with version 1');
    await screen.findByText('Written by the concierge. 1 passage changed.');
    expect(document.querySelector('ins')?.textContent).toBe('before all.');
    expect(document.querySelector('del')?.textContent).toBe('last.');
    act(() => refresh());
    await waitFor(() => expect(sent.filter((call) => call.path === `${PLAN}/compare/1`).length).toBeGreaterThan(1));
    expect(posts(sent, `${PLAN}/explain/1`)).toHaveLength(1);
  });
});

describe('a passage', () => {
  it('is sent with a word, once, and taken back', async () => {
    let fails = true;
    const { sent } = open('#/tasks/t1/documents/plan.md', {
      [`POST ${PLAN}/react`]: () => (fails ? [503, { error: { code: 'pc', message: 'No', answered: null } }] : sample.reacted),
    });
    await choose('A fix can change this page.');
    fireEvent.click(button(/Ask about it/));
    const send = () => sheet().getByRole<HTMLButtonElement>('button', { name: 'Send to Dev' });
    expect(send().disabled).toBe(true);
    sheet().getByText('A fix can change this page.');
    fireEvent.change(sheet().getByRole('textbox'), { target: { value: 'Which one?' } });
    fireEvent.click(send());
    await sheet().findByRole('alert');
    fails = false;
    fireEvent.click(send());
    await screen.findByText('Sent to Dev');
    const bodies = posts(sent, `${PLAN}/react`).map((call) => call.body as ReactBody);
    expect(bodies).toHaveLength(2);
    expect(bodies[1]).toMatchObject({ kind: 'ask', version: 2, quote: 'A fix can change this page.', text: 'Which one?' });
    expect(bodies[1]!.key).toBe(bodies[0]!.key);
    fireEvent.click(button('Take back'));
    await screen.findByText('Taken back');
    expect(posts(sent, '/api/tasks/t1/reactions/undo').map((call) => call.body)).toEqual([sample.reacted.made]);
  });

  it('may be noted without a word', async () => {
    const { sent } = open('#/tasks/t1/documents/plan.md');
    await choose('A fix can change this page.');
    fireEvent.click(button(/Note it/));
    fireEvent.click(sheet().getByRole('button', { name: 'Keep' }));
    await waitFor(() => expect(posts(sent, `${PLAN}/react`)[0]?.body).toMatchObject({ kind: 'note', text: '' }));
  });

  it('is also chosen in a list, without selecting text', async () => {
    Element.prototype.scrollIntoView = vi.fn();
    open('#/tasks/t1/documents/plan.md');
    fireEvent.click(await screen.findByRole('button', { name: 'React to a passage' }));
    fireEvent.click(sheet().getByRole('button', { name: 'A fix can change this page.' }));
    await act(() => new Promise((resolve) => setTimeout(resolve, 20)));
    expect(getSelection()?.toString()).toBe('A fix can change this page.');
    document.dispatchEvent(new Event('selectionchange'));
    await screen.findByRole('button', { name: /Ask about it/ });
  });
});

describe('what happened', () => {
  it('is told by the concierge when asked, and again', async () => {
    const { sent } = open('#/');
    const ask = await screen.findByRole('button', { name: 'What happened?' });
    expect(posts(sent, '/api/story')).toHaveLength(0);
    fireEvent.click(ask);
    expect((await sheet().findByRole('link', { name: 'is done' })).getAttribute('href')).toBe('#/tasks/t2');
    fireEvent.click(sheet().getByRole('button', { name: 'Write it again' }));
    await waitFor(() => expect(posts(sent, '/api/story')).toHaveLength(2));
    fireEvent.click(await sheet().findByRole('button', { name: 'Close' }));
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('is not offered when the concierge is off', async () => {
    open('#/', { 'GET /api/board': sample.board });
    await screen.findByRole('button', { name: 'All seen' });
    expect(screen.queryByRole('button', { name: 'What happened?' })).toBeNull();
  });
});
