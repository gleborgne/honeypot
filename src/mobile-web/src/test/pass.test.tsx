// "Handle all": one pass through what waits, the tasks that stopped included, and its end.

import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { BoardView } from '../api/types/BoardView';
import type { StoppedCard } from '../api/types/StoppedCard';
import { screenFor } from '../app';
import { useRoute } from '../state/router';
import { ARM_MS } from '../ui/sheet';
import { draw, gateway, type Route } from './gateway';
import * as sample from './samples';

const stopped: StoppedCard = {
  task: 't5',
  title: 'Update the footer',
  project: 'docs',
  kind: 'interrupted',
  sentence: 'Stopped with HoneyPot.',
  when: 'since 09:10',
  execution: 'run-5',
  can_resume: true,
};
const failed: StoppedCard = { ...stopped, task: 't6', title: 'Move the files', kind: 'failed', sentence: 'The step Build failed.', can_resume: false };
const reviewCard = { ...sample.review.card, task: 't3', task_title: 'New menu' };
const row = sample.board.groups[0]!.rows[0]!;

const board: BoardView = {
  ...sample.board,
  title: '3 wait for you',
  turns: [
    { task: 't1', request: 'r1', holds: true },
    { task: 't5', request: null, holds: true },
    { task: 't3', request: 'r3', holds: true },
  ],
  requests: [sample.permissionCard, reviewCard],
  stopped: [stopped],
  groups: [
    {
      kind: 'your_turn',
      title: 'Your turn',
      closes: [],
      rows: [
        { ...row, project: 'website' },
        { ...row, id: 't5', title: stopped.title, sentence: stopped.sentence, project: 'docs', request: null, more: null },
        { ...row, id: 't3', title: 'New menu', sentence: 'The work is ready.', request: 'r3', more: null },
      ],
    },
  ],
};

function Page() {
  return screenFor(useRoute());
}

function open(hash: string, over: Record<string, Route> = {}) {
  const sent = gateway({
    'GET /api/board': board,
    'GET /api/requests/r1': sample.permission,
    'GET /api/requests/r3': { ...sample.review, card: reviewCard },
    ...over,
  });
  location.hash = hash;
  draw(<Page />);
  return sent;
}

const heading = (name: string) => screen.findByRole('heading', { name });
const tap = (name: string) => fireEvent.click(screen.getByRole('button', { name }));
const first = () => within(screen.getByRole('article'));
const line = (name: RegExp) => screen.getByRole('link', { name }).getAttribute('href');
const posts = (sent: ReturnType<typeof gateway>, path: string) => sent.filter((call) => call.method === 'POST' && call.path === path);

describe('handle all', () => {
  it('goes through the stopped tasks too, never back to a skipped one, and ends on what is left', async () => {
    open('#/');
    fireEvent.click(await screen.findByRole('link', { name: /Handle all/ }));
    await heading('Task 1 of 3');
    tap('Skip');
    await heading('Task 2 of 3');
    screen.getByText('Stopped with HoneyPot.');
    tap('Skip');
    await heading('Task 3 of 3');
    tap('Skip');
    await heading('End of the list');
    screen.getByRole('heading', { name: '3 tasks are left' });
    screen.getByText('You skipped 3.');
    screen.getByText('1 task has stopped and waits for you to look at it.');
    expect(screen.getByRole('link', { name: /Update the footer/ }).getAttribute('href')).toBe('#/turns/t5');
    tap('Go through them again');
    await heading('Task 1 of 3');
    expect(location.hash).toBe('#/requests/r1');
  });

  it('does not count what was answered among what is left', async () => {
    open('#/requests/r1');
    await heading('Task 1 of 3');
    tap('Deny');
    await screen.findByText('Denied.');
    fireEvent.click(screen.getByRole('link', { name: 'Next task' }));
    await heading('Task 2 of 3');
    tap('Skip');
    await heading('Task 3 of 3');
    tap('Skip');
    await screen.findByRole('heading', { name: '2 tasks are left' });
  });

  it('resumes a stopped task, not with the second half of a double tap', async () => {
    const sent = open('#/turns/t5');
    vi.useFakeTimers({ toFake: ['Date'] });
    await screen.findByText('Stopped with HoneyPot.');
    tap('Resume');
    expect(posts(sent, '/api/tasks/t5/control')).toEqual([]);
    vi.setSystemTime(Date.now() + ARM_MS);
    tap('Resume');
    await screen.findByText('The task starts again.');
    expect(posts(sent, '/api/tasks/t5/control')[0]?.body).toEqual({ action: 'resume', confirmed: false, execution: 'run-5' });
    expect(screen.getByRole('link', { name: 'Next request' }).getAttribute('href')).toBe('#/requests/r3');
  });

  it('says that everything is handled when nothing is left', async () => {
    open('#/turns', { 'GET /api/board': { ...board, turns: [], requests: [], stopped: [], groups: [] } });
    await screen.findByRole('heading', { name: 'Everything is handled' });
    expect(screen.queryByRole('button', { name: 'Go through them again' })).toBeNull();
  });

  it('lets the offer of a team be skipped', async () => {
    const offer = { ...sample.permissionCard, id: 'r8', kind: 'plan_review', task: 't8', task_title: 'Big one', team: 'offer' };
    const turns = [{ task: 't8', request: 'r8', holds: true }, board.turns[2]!];
    const view = { task: 't8', offer: null, team: null, plan: null, open_plan: '' };
    open('#/', { 'GET /api/board': { ...board, turns, requests: [offer, reviewCard], stopped: [] }, 'GET /api/tasks/t8/team': view });
    fireEvent.click(await screen.findByRole('link', { name: /Handle all/ }));
    // The Board has a "Skip" of its own.
    await waitFor(() => expect(screen.queryByRole('link', { name: /Handle all/ })).toBeNull());
    fireEvent.click(await screen.findByRole('button', { name: 'Skip' }));
    await waitFor(() => expect(location.hash).toBe('#/requests/r3'));
  });
});

describe('the cards of what waits', () => {
  it('show the first one whole, a line for each of the next ones, and put a skipped one last', async () => {
    open('#/', {
      'GET /api/board': {
        ...board,
        stopped: [stopped, failed],
        groups: [{ ...board.groups[0]!, rows: [...board.groups[0]!.rows, { ...row, id: 't6', title: failed.title, sentence: failed.sentence, request: null, more: null }] }],
      },
    });
    await heading('3 wait for you');
    vi.useFakeTimers({ toFake: ['Date'] });
    const skip = () => {
      // Not the second half of a double tap.
      vi.setSystemTime(Date.now() + ARM_MS);
      tap('Skip');
    };
    first().getByText('Permission · website');
    first().getByRole('link', { name: 'See the request' });
    expect(line(/New menu.*Review/)).toBe('#/tasks/t3');
    expect(line(/Update the footer.*Stopped/)).toBe('#/tasks/t5');
    expect(line(/Move the files/)).toBe('#/tasks/t6');
    skip();
    first().getByText('Stopped · docs');
    first().getByRole('button', { name: 'Resume' });
    expect(line(/Ship the new pricing page/)).toBe('#/tasks/t1');
    skip();
    first().getByText('Review · docs');
    first().getByRole('link', { name: 'Review it' });
    skip();
    expect(first().getByRole('link', { name: 'See the failure' }).getAttribute('href')).toBe('#/tasks/t6');
    skip();
    first().getByText('Permission · website');
  });

  it('resume a stopped task from the Board', async () => {
    const sent = open('#/', { 'GET /api/board': { ...board, requests: [], groups: [{ ...board.groups[0]!, rows: [board.groups[0]!.rows[1]!] }] } });
    fireEvent.click(await screen.findByRole('button', { name: 'Resume' }));
    await screen.findByText('The task starts again.');
    expect(posts(sent, '/api/tasks/t5/control')).toHaveLength(1);
  });
});
