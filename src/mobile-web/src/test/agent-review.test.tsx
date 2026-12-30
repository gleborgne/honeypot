// The review by an agent: what is ticked, what the button says of it, and what is sent.

import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it } from 'vitest';
import type { AgentReviewView } from '../api/types/AgentReviewView';
import type { RemarkView } from '../api/types/RemarkView';
import type { ReviewEntryView } from '../api/types/ReviewEntryView';
import type { ReviewFormView } from '../api/types/ReviewFormView';
import type { ReviewOpinionView } from '../api/types/ReviewOpinionView';
import { screenFor } from '../app';
import { forgetTicks } from '../state/remark-ticks';
import { refresh } from '../state/resource';
import { parseRoute } from '../state/router';
import { draw, gateway, type Route } from './gateway';
import { newTaskChoices, permissionCard, task } from './samples';

const REVIEW = '/api/tasks/t1/review';

function remark(id: number, over: Partial<RemarkView> = {}): RemarkView {
  return { id, title: `Remark ${id}`, text: 'Why', severity: 'medium', severity_word: 'medium', place: `src/a.ts, line ${id}`, opens: true, unplaced: null, ticked: true, became: null, by: null, label: `Send remark ${id}`, ...over };
}

const opinion: ReviewOpinionView = {
  review: 'exec-r',
  by: 'Reviewer, Claude Opus',
  time: '6 min',
  before: null,
  fallback: null,
  summary: 'The request is covered.',
  remarks: [remark(1), remark(2), remark(3, { ticked: false, severity: 'light' })],
  decide: {
    fix: ['Send back', 'Send back 1 remark', 'Send back 2 remarks', 'Send back 3 remarks'],
    confirm: null,
    keep: 'Keep as points',
    dismiss: 'Dismiss',
    dismiss_titles: ['Dismiss', 'Dismiss 1 remark', 'Dismiss 2 remarks', 'Dismiss 3 remarks'],
    why: 'Why, if you like',
    hints: ['Tick a remark.', 'Dev gets it.', 'Dev gets the ticked ones.', 'Dev gets them all.'],
    stays: [1, 2, 3].map((id) => ({ remark: id, text: `Number ${id} stays here.` })),
  },
};

const none: AgentReviewView = { task: 't1', title: 'Speakers', form: null, running: null, failed: null, ask: null, opinion: null, request: 'req-1' };
const done: AgentReviewView = { ...none, opinion };

const form: ReviewFormView = {
  lead: 'A second agent reads.',
  model_label: 'Agent',
  models: [
    { id: 'opus', name: 'Claude, Opus', note: 'advised', chosen: true, cost: 'Cost: 40,000 tokens', fallback: null, problem: null },
    { id: 'haiku', name: 'Claude, Haiku', note: null, chosen: false, cost: 'Cost: unknown', fallback: null, problem: null },
    { id: 'gpt', name: 'Codex, GPT', note: null, chosen: false, cost: 'Cost: unknown', fallback: null, problem: null },
  ],
  most: 2,
  instructions_label: 'Instructions',
  instructions_hint: 'What to look at first',
  scope_label: 'What to read',
  scopes: [
    { scope: 'all', title: 'The whole task', detail: '12 files', chosen: true },
    { scope: 'last_batch', title: 'The last batch', detail: '4 files', chosen: false },
  ],
  problem: null,
  start: 'Start the review',
};
const running: AgentReviewView = { ...none, running: { bar: { review: 'exec-r', text: 'Review in progress', stop: 'Stop the review' }, text: 'It reads.', fallback: null, readers: [] } };

function open(hash: string, routes: Record<string, Route>) {
  const sent = gateway(routes);
  location.hash = hash;
  draw(screenFor(parseRoute(hash)));
  return sent;
}

const button = (name: string) => screen.findByRole('button', { name });
const tick = (id: number) => fireEvent.click(screen.getByRole('checkbox', { name: `Send remark ${id}` }));
const posts = (sent: ReturnType<typeof gateway>) => sent.filter((call) => call.method === 'POST');

beforeEach(forgetTicks);

describe('the remarks', () => {
  it('the button follows what is ticked, and sends it once', async () => {
    const sent = open('#/tasks/t1/review', { [`GET ${REVIEW}`]: done, [`POST ${REVIEW}/remarks`]: { text: 'Sent to Dev' } });
    await button('Send back 2 remarks');
    screen.getByText('Dev gets the ticked ones. Number 3 stays here.');
    tick(3);
    screen.getByText('Dev gets them all.');
    tick(1);
    const send = await button('Send back 2 remarks');
    fireEvent.click(send);
    fireEvent.click(send);
    await screen.findByText('Sent to Dev');
    expect(posts(sent).map((call) => call.body)).toEqual([expect.objectContaining({ review: 'exec-r', remarks: [2, 3], action: 'fix', reason: null, confirmed: false })]);
  });

  it('with none ticked, the dark button is to read it oneself', async () => {
    open('#/tasks/t1/review', { [`GET ${REVIEW}`]: done });
    await button('Send back 2 remarks');
    tick(1);
    tick(2);
    expect(screen.getByRole('link', { name: 'Review it yourself' }).getAttribute('href')).toBe('#/requests/req-1');
    expect(screen.queryByRole('button', { name: /Send back/ })).toBeNull();
  });

  it('dismisses with a reason, or without', async () => {
    const sent = open('#/tasks/t1/review', { [`GET ${REVIEW}`]: done, [`POST ${REVIEW}/remarks`]: { text: 'Dismissed' } });
    fireEvent.click(await button('Keep as points, or dismiss'));
    fireEvent.click(screen.getByRole('button', { name: 'Dismiss' }));
    const field = screen.getByRole('textbox', { name: 'Dismiss 2 remarks' });
    fireEvent.submit(field.closest('form') as HTMLFormElement);
    await screen.findByText('Dismissed');
    expect(posts(sent)[0]?.body).toMatchObject({ remarks: [1, 2], action: 'dismiss', reason: null });
  });

  it('one decided on the PC loses its box and its place in the count', async () => {
    let view = done;
    open('#/tasks/t1/review', { [`GET ${REVIEW}`]: () => view });
    await button('Send back 2 remarks');
    const became = { text: 'Point 1, to check', point: 1 };
    view = { ...done, opinion: { ...opinion, remarks: [remark(1, { became }), remark(2), remark(3, { ticked: false })] } };
    await act(async () => refresh());
    await button('Send back 1 remark');
    expect(screen.queryByRole('checkbox', { name: 'Send remark 1' })).toBeNull();
    expect(screen.getByRole('link', { name: 'Point 1, to check' }).getAttribute('href')).toBe('#/tasks/t1/points/1');
  });

  it('the place opens the code; one that is gone says it', async () => {
    open('#/tasks/t1/review', { [`GET ${REVIEW}`]: done });
    const place = await screen.findByRole('link', { name: 'src/a.ts, line 1' });
    expect(place.getAttribute('href')).toBe('#/tasks/t1/review/code/1');
  });

  it('a place that is gone is said, with nothing to try again', async () => {
    open('#/tasks/t1/review/code/1', { [`GET ${REVIEW}/code/1`]: [409, { error: { code: 'place_gone', message: 'This place changed.', answered: null } }] });
    await screen.findByText('This place changed.');
    expect(screen.queryByRole('button', { name: 'Try again' })).toBeNull();
  });
});

describe('asking for one', () => {
  it('sends the agents, the files and the instructions chosen, then gives way to the review', async () => {
    let view: AgentReviewView = { ...none, form };
    const sent = open('#/tasks/t1/review/ask', {
      [`GET ${REVIEW}`]: () => view,
      [`POST ${REVIEW}`]: () => {
        view = running;
        return { text: 'The review starts' };
      },
    });
    fireEvent.click(await screen.findByRole('button', { name: /^Agent.*Claude, Opus/ }));
    fireEvent.click(screen.getByRole('button', { name: 'Claude, Haiku' }));
    // Two at most here: the third changes nothing.
    fireEvent.click(screen.getByRole('button', { name: 'Codex, GPT' }));
    fireEvent.click(screen.getByRole('button', { name: 'Keep these agents' }));
    screen.getByText('Claude, Haiku · Cost: unknown');
    fireEvent.change(screen.getByRole('textbox', { name: 'Instructions' }), { target: { value: 'Look at security' } });
    fireEvent.click(await screen.findByRole('button', { name: /^What to read.*12 files/ }));
    fireEvent.click(screen.getByRole('button', { name: 'The last batch 4 files' }));
    fireEvent.click(await button('Start the review'));
    await waitFor(() => expect(location.hash).toBe('#/tasks/t1/review'));
    expect(posts(sent)[0]?.body).toMatchObject({ readers: ['opus', 'haiku'], scope: 'last_batch', instructions: 'Look at security' });
  });

  it('refused: says why, and cannot be sent', async () => {
    open('#/tasks/t1/review/ask', { [`GET ${REVIEW}`]: { ...none, form: { ...form, problem: 'No quota left.' } } });
    await screen.findByText('No quota left.');
    expect((await button('Start the review')).hasAttribute('disabled')).toBe(true);
  });
});

describe('on the page of the task', () => {
  const entry: ReviewEntryView = { running: null, failed: null, opinion: null, ask: null };
  const shows = (agent_review: ReviewEntryView, more: Record<string, Route> = {}) => open('#/tasks/t1', { 'GET /api/tasks/t1': { ...task, has_review_entry: true }, [`GET ${REVIEW}/entry`]: agent_review, ...more });

  it('a running one stops by its name', async () => {
    const bar = { review: 'exec-r', text: 'Review in progress', stop: 'Stop the review' };
    const sent = shows({ ...entry, running: bar }, { [`POST ${REVIEW}/stop`]: { text: 'Stopped' } });
    fireEvent.click(await button('Stop the review'));
    await screen.findByText('Stopped');
    expect(posts(sent).find((call) => call.path === `${REVIEW}/stop`)?.body).toMatchObject({ review: 'exec-r' });
  });

  it('a failed one starts again as it was', async () => {
    const sent = shows({ ...entry, failed: 'The review failed.', ask: { label: 'Start again', again: 'last_batch', readers: ['claude|sonnet|'], problem: null } }, { [`POST ${REVIEW}`]: { text: 'Started' } });
    fireEvent.click(await button('Start again'));
    await screen.findByText('Started');
    expect(posts(sent).find((call) => call.path === REVIEW)?.body).toMatchObject({ readers: ['claude|sonnet|'], scope: 'last_batch' });
  });

  it('a failed one whose agent is gone leads to the form, beside the review of the human too', async () => {
    const card = { ...permissionCard, kind: 'review' as const, quick: false };
    const agent_review: ReviewEntryView = { ...entry, failed: 'The review failed.', ask: { label: 'Start again', again: null, readers: [], problem: null } };
    open('#/tasks/t1', { [`GET ${REVIEW}/entry`]: agent_review, 'GET /api/tasks/t1': { ...task, has_review_entry: true, ask: { card, title: 'Your turn', detail: '', mood: 'yours', sentence: 'Read it', options: [] } } });
    const links = await screen.findAllByRole('link', { name: 'Start again' });
    expect(links.map((link) => link.getAttribute('href'))).toEqual(['#/tasks/t1/review/ask']);
  });

  it('asking for one leads to its form; not possible, it says why', async () => {
    shows({ ...entry, ask: { label: 'Ask for a review', again: null, readers: [], problem: null } });
    expect((await screen.findByRole('link', { name: 'Ask for a review' })).getAttribute('href')).toBe('#/tasks/t1/review/ask');
  });
});

describe('with a new task', () => {
  it('the box of the project is sent with the start, and its cost shown once ticked', async () => {
    const [first, ...rest] = newTaskChoices.projects;
    const agent_review = { label: 'Ask for a review at the end', ticked: false, model: 'Claude, Opus', detail: 'Another agent reads.', cost: 'Cost: 40,000 tokens', fallback: null, problem: null };
    const sent = open('#/new', { 'GET /api/new-task': { ...newTaskChoices, projects: [{ ...first, agent_review }, ...rest] }, 'POST /api/tasks': { id: 't9', warning: null } });
    const box = await screen.findByRole('checkbox', { name: 'Ask for a review at the end' });
    expect(screen.queryByText('Cost: 40,000 tokens')).toBeNull();
    fireEvent.click(box);
    screen.getByText('Cost: 40,000 tokens');
    fireEvent.change(screen.getAllByRole('textbox')[0] as HTMLElement, { target: { value: 'A thing' } });
    fireEvent.click(await button('Create and start'));
    await waitFor(() => expect(posts(sent).find((call) => call.path === '/api/tasks')?.body).toMatchObject({ agent_review: true }));
  });
});
