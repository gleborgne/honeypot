// The team of a task and its two versions of a file: one tap acts once, and what was answered
// elsewhere is said, not shown as an error.

import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { TeamPageView } from '../api/types/TeamPageView';
import type { VersionsPageView } from '../api/types/VersionsPageView';
import { screenFor } from '../app';
import { parseRoute, requestHref } from '../state/router';
import { ARM_MS } from '../ui/sheet';
import { draw, gateway, type Route } from './gateway';
import { permission, permissionCard } from './samples';

const TEAM = '/api/tasks/t1/team';
const VERSIONS = '/api/tasks/t1/versions/req-v';

const nobody: TeamPageView = { task: 't1', title: 'Speakers', plan: null, open_plan: 'Open the plan', offer: null, team: null };

const offered: TeamPageView = {
  ...nobody,
  plan: 'req-plan',
  offer: {
    document: 'plan-b',
    version: 3,
    seen: 'rev-1',
    lead: '2 parts can go on together.',
    parts: [{ name: 'Screen', model: 'Sonnet', work: 'The list', detail: 'Step 1' }],
    apart: 'No file in common.',
    fallback: null,
    cost: 'Cost: unknown',
    start: 'Start 2 agents',
    alone: 'Start one agent',
    confirm: null,
  },
};

const failed: TeamPageView = {
  ...nobody,
  team: {
    run: 'run-a',
    down: [
      {
        agent: 'dev-3',
        request: 'req-down',
        title: 'Service failed',
        at: '11:07',
        text: 'The test database does not answer.',
        choices: [
          { choice: 'restart', label: 'Restart Service', primary: true, does: 'It goes on in its copy.', confirm: null },
          { choice: 'without_it', label: 'Go on without it', primary: false, does: 'Its steps are not done.', confirm: { title: 'Without it?', text: 'Its steps are lost.', button: 'Yes, without it' } },
        ],
      },
    ],
    versions: null,
    groups: [{ title: 'At work', agents: [{ id: 'dev-2', name: 'Screen', state: 'works', time: '34 min', words: 'Writes the search.', open: 'Open the agent', spoken: 'Screen, at work.' }] }],
    shared: [],
  },
};

const versions: VersionsPageView = {
  task: 't1',
  path: 'src/Speakers.tsx',
  detail: 'Screen and Service changed the same lines.',
  left: { title: 'Version of Screen', said: null, lines: [{ text: 'filter', added: true }], note: null },
  right: { title: 'Version of Service', said: null, lines: [{ text: 'sort', added: true }], note: null },
  settle: { request: 'req-v', keep_left: 'Keep the version of Screen', keep_right: 'Keep the version of Service', say: 'Say what to keep', example: 'Both', on_pc: null, kept: 'The other one stays.', confirm: null },
  read_only: null,
};

const taken = [409, { error: { code: 'already_answered', message: 'Already answered', answered: { sentence: 'Answered on the PC at 11:09.', by: 'pc' } } }];

function open(hash: string, routes: Record<string, Route>) {
  const sent = gateway(routes);
  location.hash = hash;
  draw(screenFor(parseRoute(hash)));
  return sent;
}

const button = (name: string) => screen.findByRole('button', { name });
const posts = (sent: ReturnType<typeof gateway>) => sent.filter((call) => call.method === 'POST');

afterEach(() => vi.useRealTimers());

describe('the offer of a team', () => {
  it('two taps start it once, for the plan on the screen', async () => {
    const sent = open('#/tasks/t1/team', { [`GET ${TEAM}`]: offered, [`POST ${TEAM}`]: { text: '2 agents start' } });
    const start = await button('Start 2 agents');
    fireEvent.click(start);
    fireEvent.click(start);
    await screen.findByText('2 agents start');
    expect(posts(sent).map((call) => call.body)).toEqual([expect.objectContaining({ document: 'plan-b', version: 3, seen: 'rev-1', start: true, confirmed: false })]);
    expect(screen.getByRole('link', { name: 'Open the plan' }).getAttribute('href')).toBe('#/requests/req-plan');
  });

  it('one answered on the PC is said, not shown as an error', async () => {
    open('#/tasks/t1/team', { [`GET ${TEAM}`]: offered, [`POST ${TEAM}`]: taken });
    fireEvent.click(await button('Start one agent'));
    const said = await screen.findByText('Answered on the PC at 11:09.');
    expect(said.closest('.notice')?.className).toContain('notice-ok');
  });

  it('a cut keeps the key: the same choice is sent again as the same', async () => {
    let answers: Route[] = ['offline', { text: 'Started' }];
    const sent = open('#/tasks/t1/team', {
      [`GET ${TEAM}`]: offered,
      [`POST ${TEAM}`]: () => {
        const [first, ...rest] = answers;
        answers = rest;
        return first;
      },
    });
    fireEvent.click(await button('Start 2 agents'));
    await waitFor(() => expect(posts(sent)).toHaveLength(1));
    await waitFor(async () => expect((await button('Start 2 agents')).hasAttribute('disabled')).toBe(false));
    fireEvent.click(await button('Start 2 agents'));
    await screen.findByText('Started');
    const keys = posts(sent).map((call) => (call.body as { key: string }).key);
    expect(new Set(keys).size).toBe(1);
  });
});

describe('an agent that failed', () => {
  it('names the run and the request, and asks first when work is lost', async () => {
    const path = `${TEAM}/agents/dev-3`;
    const sent = open('#/tasks/t1/team', { [`GET ${TEAM}`]: failed, [`POST ${path}`]: { text: 'Done' } });
    fireEvent.click(await button('Go on without it'));
    await screen.findByText('Its steps are lost.');
    expect(posts(sent)).toEqual([]);
    await act(async () => new Promise((done) => setTimeout(done, ARM_MS + 20)));
    fireEvent.click(screen.getByRole('button', { name: 'Yes, without it' }));
    await screen.findByText('Done');
    expect(posts(sent)[0]?.body).toMatchObject({ run: 'run-a', request: 'req-down', choice: 'without_it', confirmed: true });
  });

  it('an agent opens the thread of the task, and is named with its state', async () => {
    open('#/tasks/t1/team', { [`GET ${TEAM}`]: failed });
    const row = await screen.findByRole('link', { name: 'Screen, at work. Open the agent' });
    expect(row.getAttribute('href')).toBe('#/tasks/t1/thread');
  });

  it('is the one of the run its request comes from, on the way there and once answered', async () => {
    const which = `${TEAM}/requests/req-down`;
    const path = `${TEAM}/agents/dev-3`;
    let view = failed;
    const sent = open('#/tasks/t1/team/req-down', {
      [`GET ${which}`]: () => view,
      [`POST ${path}`]: () => {
        view = { ...failed, team: failed.team && { ...failed.team, down: [] } };
        return { text: 'Done' };
      },
    });
    fireEvent.click(await button('Restart Service'));
    await screen.findByText('Done');
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Restart Service' })).toBeNull());
    expect(sent.some((call) => call.method === 'GET' && call.path === TEAM)).toBe(false);
  });

  it('a task without a team says so', async () => {
    open('#/tasks/t1/team', { [`GET ${TEAM}`]: nobody });
    await screen.findByText('No team works on this task.');
  });
});

describe('two versions', () => {
  it('keeps one, once, then shows the team', async () => {
    const sent = open('#/tasks/t1/versions/req-v', { [`GET ${VERSIONS}`]: versions, [`POST ${VERSIONS}`]: { text: 'Kept' } });
    const keep = await button('Keep the version of Service');
    fireEvent.click(keep);
    fireEvent.click(keep);
    await waitFor(() => expect(location.hash).toBe('#/tasks/t1/team/req-v'));
    expect(posts(sent).map((call) => call.body)).toEqual([expect.objectContaining({ keep: 'right', text: null })]);
  });

  it('"Say what to keep" sends the words, and keeps them when the sending fails', async () => {
    open('#/tasks/t1/versions/req-v', { [`GET ${VERSIONS}`]: versions, [`POST ${VERSIONS}`]: 'offline' });
    fireEvent.click(await button('Say what to keep'));
    const field = screen.getByRole('textbox');
    fireEvent.change(field, { target: { value: 'Both, sorted' } });
    fireEvent.submit(field.closest('form') as HTMLFormElement);
    await waitFor(() => expect(document.querySelector('dialog .notice')).not.toBeNull());
    expect((screen.getByRole('textbox') as HTMLTextAreaElement).value).toBe('Both, sorted');
    expect(location.hash).toBe('#/tasks/t1/versions/req-v');
  });

  it('without a supervisor, mixing them is for the computer', async () => {
    const settle = versions.settle && { ...versions.settle, say: null, example: null, on_pc: 'To mix both, open the task on the computer.' };
    open('#/tasks/t1/versions/req-v', { [`GET ${VERSIONS}`]: { ...versions, settle } });
    await screen.findByText('To mix both, open the task on the computer.');
    expect(screen.queryByRole('button', { name: 'Say what to keep' })).toBeNull();
  });

  it('only shows them while an agent works', async () => {
    open('#/tasks/t1/versions/shared-0-run-a', { 'GET /api/tasks/t1/versions/shared-0-run-a': { ...versions, settle: null, read_only: 'Service still works.' } });
    await screen.findByText('Service still works.');
    expect(screen.queryByRole('button', { name: /Keep/ })).toBeNull();
  });

  it('settled on the PC: says it and leads to the team', async () => {
    open('#/tasks/t1/versions/req-v', { [`GET ${VERSIONS}`]: taken });
    await screen.findByText('Answered on the PC at 11:09.');
    expect(screen.getByRole('link', { name: 'See the team' }).getAttribute('href')).toBe('#/tasks/t1/team/req-v');
  });
});

describe('a request of a team', () => {
  it('opens on the screen of the team', () => {
    expect(requestHref(permissionCard)).toBe(`#/requests/${permissionCard.id}`);
    expect(requestHref({ ...permissionCard, team: 'offer' })).toBe(`#/tasks/${permissionCard.task}/team`);
    expect(requestHref({ ...permissionCard, team: 'team' })).toBe(`#/tasks/${permissionCard.task}/team/${permissionCard.id}`);
    expect(requestHref({ ...permissionCard, team: 'versions' })).toBe(`#/tasks/${permissionCard.task}/versions/${permissionCard.id}`);
  });

  it('an old address of the request leads there', async () => {
    const card = { ...permission.card, team: 'team' as const };
    open('#/requests/r1', { 'GET /api/requests/r1': { ...permission, card, choices: [] } });
    await waitFor(() => expect(location.hash).toBe(`#/tasks/${card.task}/team/${card.id}`));
  });
});
