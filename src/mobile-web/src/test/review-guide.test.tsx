// The guided review of the phone: what leaves with each answer, and what is never lost.

import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { GuidedRequest } from '../api/types/GuidedRequest';
import type { GuidedView } from '../api/types/GuidedView';
import type { RequestView } from '../api/types/RequestView';
import { screenFor } from '../app';
import { forgetReviews } from '../state/review-message';
import { parseRoute } from '../state/router';
import { draw, gateway, type Route } from './gateway';
import { review as sample } from './samples';

const REQUEST = '/api/requests/r3';
const REVIEW = `${REQUEST}/review`;
const request: RequestView = { ...sample, review: null, choices: [], guided: true };

function page(point: number, next: number | null): GuidedRequest {
  return {
    point,
    name: `Point ${point}`,
    title: `Title ${point}`,
    state: 'to_check',
    word: 'to review',
    asked_title: 'Your request',
    sent_back: null,
    asked: null,
    place: null,
    pictures: [],
    answer_title: 'Answer from Dev',
    answer: 'Done.',
    proof_title: null,
    proof: null,
    shown: [],
    agent: null,
    criteria: [],
    opinion: null,
    buttons: [
      { kind: 'good', label: 'It is good', dark: true },
      { kind: 'redo', label: 'Do again', dark: false },
    ],
    menu: [],
    form: { title: 'Do again', text: '', placeholder: 'What is wrong', save: 'Note', cancel: 'Cancel', foot: 'Leaves with the changes.', pictures: [], words: { photo: 'Photo', other: 'Another', remove: 'Remove' } },
    progress: { text: `request ${point - 10} of 2`, at: point - 10, done: [false, false] },
    code: { title: 'Code changed', count: null, summary: null, mixed: null, notes: [], files: [], open: null },
    next,
  };
}

function guided(over: Partial<GuidedView> = {}): GuidedView {
  return {
    card: sample.card,
    subtitle: 'Website, review',
    batch: null,
    requests: {
      title: 'Your requests',
      count: '2',
      rows: [
        { point: 11, number: 11, title: 'Title 11', state: 'to_check', word: 'to review', moved: null },
        { point: 12, number: 12, title: 'Title 12', state: 'to_check', word: 'to review', moved: null },
      ],
      folded: { text: '1 unchanged since you agreed', rows: [{ point: 9, number: 9, title: 'Old one', state: 'unchanged', word: 'unchanged', moved: null }] },
    },
    rest: null,
    criteria: null,
    pages: [page(11, 12), page(12, null)],
    parts: [],
    whole: 'All the code',
    foot: { text: null, approve: { label: 'Approve', dark: false, enabled: true }, corrections: { label: 'Changes', dark: false, enabled: true } },
    corrections: { title: 'Ask for changes', placeholder: 'Message', write_first: true, also: 'Leave too', leaving: [], edits: null, stays: null, send: 'Send the changes', why_without_message: 'Write what to change.', cancel: 'Cancel' },
    open: null,
    draft: { message: '', revision: 3 },
    seen: 'code-1',
    held: null,
    unreadable: null,
    confirm_approve: null,
    confirm_changes: null,
    ...over,
  };
}

const done = { done: { text: 'Sent', task: null }, refused: null };

function open(hash: string, routes: Record<string, Route>) {
  forgetReviews();
  const sent = gateway({ [`GET ${REQUEST}`]: request, [`GET ${REVIEW}`]: guided(), ...routes });
  location.hash = hash;
  draw(screenFor(parseRoute(hash)));
  return sent;
}

const settle = () => act(async () => new Promise((end) => setTimeout(end, 0)));
const tap = async (name: string | RegExp) => fireEvent.click(await screen.findByRole('button', { name }));
const type = (label: string, value: string) => fireEvent.change(screen.getByRole('textbox', { name: label }), { target: { value } });
const posts = (sent: ReturnType<typeof gateway>) => sent.filter((call) => call.method === 'POST' && call.path.startsWith(REVIEW));

describe('the summary', () => {
  it('folds what did not move since the agreement', async () => {
    open('#/requests/r3', {});
    await screen.findByText('Title 11');
    expect(screen.queryByText('Old one')).toBeNull();
    await tap('1 unchanged since you agreed');
    screen.getByText('Old one');
  });

  it('saves the message before the corrections leave, and names its new revision', async () => {
    const sent = open('#/requests/r3', {
      [`POST ${REVIEW}/draft`]: { revision: 4, conflict: null },
      [`POST ${REVIEW}/corrections`]: done,
    });
    await tap('Changes');
    type('Ask for changes', 'Keep the old shortcut');
    await tap('Send the changes');
    await screen.findByText('Sent');
    expect(posts(sent).map((call) => call.path)).toEqual([`${REVIEW}/draft`, `${REVIEW}/corrections`]);
    expect(posts(sent)[1]?.body).toMatchObject({ message: 'Keep the old shortcut', revision: 4, seen: 'code-1' });
  });

  it('sends no answer while another device wrote since, and lets the human choose', async () => {
    const conflict = { text: 'Written elsewhere.', take: 'Take it', keep: 'Keep mine', message: 'From the PC' };
    const sent = open('#/requests/r3', { [`POST ${REVIEW}/draft`]: { revision: 7, conflict } });
    await tap('Changes');
    type('Ask for changes', 'Mine');
    await tap('Send the changes');
    await screen.findByText('Written elsewhere.');
    expect(posts(sent).map((call) => call.path)).toEqual([`${REVIEW}/draft`]);
    await tap('Take it');
    expect((screen.getByRole('textbox', { name: 'Ask for changes' }) as HTMLTextAreaElement).value).toBe('From the PC');
  });

  it('keeps every word when the connection is cut', async () => {
    open('#/requests/r3', { [`POST ${REVIEW}/draft`]: 'offline', [`POST ${REVIEW}/corrections`]: done });
    await tap('Changes');
    type('Ask for changes', 'Not lost');
    await tap('Send the changes');
    await settle();
    await tap(/close/i);
    await tap('Changes');
    expect((screen.getByRole('textbox', { name: 'Ask for changes' }) as HTMLTextAreaElement).value).toBe('Not lost');
  });

  it('asks which of the three over open points, never a plain yes', async () => {
    const choices = {
      title: 'Point 16 is to take up',
      note: null,
      back: 'Back',
      choices: [
        { choice: 'send_back' as const, label: 'Send it back to Dev', detail: 'The task goes on' },
        { choice: 'new_task' as const, label: 'Make a next task', detail: 'Approves this one' },
        { choice: 'accept' as const, label: 'Approve anyway', detail: 'The point is set aside' },
      ],
    };
    const sent = open('#/requests/r3', { [`GET ${REVIEW}`]: guided({ open: choices }), [`POST ${REVIEW}/approve`]: done });
    await tap('Approve');
    const sheet = await screen.findByRole('dialog');
    expect(posts(sent)).toEqual([]);
    fireEvent.click(within(sheet).getByRole('button', { name: /Make a next task/ }));
    await screen.findByText('Sent');
    expect(posts(sent)[0]?.body).toMatchObject({ open: 'new_task', seen: 'code-1', revision: 3 });
  });

  it('says a refusal with its way out, which asks again with a new key', async () => {
    let answers = 0;
    const refused = { done: null, refused: { text: 'The code changed.', ways: [{ way: 'send_anyway', label: 'Send anyway' }], open: null } };
    const sent = open('#/requests/r3', { [`POST ${REVIEW}/approve`]: () => (answers++ === 0 ? refused : done) });
    await tap('Approve');
    await screen.findByText('The code changed.');
    await tap('Send anyway');
    await screen.findByText('Sent');
    const [first, second] = posts(sent).map((call) => (call.body as { key: string }).key);
    expect(first).not.toBe(second);
  });

  it('reads a review without points', async () => {
    open('#/requests/r3', { [`GET ${REVIEW}`]: guided({ requests: null, pages: [] }) });
    await screen.findByRole('link', { name: 'All the code' });
    expect(screen.queryByText('Your requests')).toBeNull();
  });
});

describe('one request', () => {
  it('has the dark button last, and goes to the next one once found good', async () => {
    const sent = open('#/requests/r3/review/11', { 'POST /api/tasks/t1/points/11/judge': { done: null } });
    await screen.findByText('Title 11');
    const names = screen.getAllByRole('button').map((button) => button.textContent);
    expect(names.indexOf('Do again')).toBeLessThan(names.indexOf('It is good'));
    await tap('It is good');
    await waitFor(() => expect(location.hash).toBe('#/requests/r3/review/12'));
    const judged = sent.find((call) => call.path.endsWith('/judge'));
    expect(judged?.body).toMatchObject({ good: true, seen: 'code-1' });
  });

  it('keeps the note when its sheet is closed', async () => {
    open('#/requests/r3/review/11', {});
    await tap('Do again');
    type('Do again', 'Still open');
    await tap(/cancel|close/i);
    await tap('Do again');
    expect((screen.getByRole('textbox', { name: 'Do again' }) as HTMLTextAreaElement).value).toBe('Still open');
  });
});
