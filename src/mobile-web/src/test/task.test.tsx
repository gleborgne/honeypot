// A task and its agents: the header, the four views, the steps, the page of an agent.

import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { AgentPageView } from '../api/types/AgentPageView';
import type { TaskView } from '../api/types/TaskView';
import { screenFor } from '../app';
import { go, useRoute } from '../state/router';
import { draw, gateway, type Route } from './gateway';
import * as sample from './samples';

const BUILDER = '#/tasks/t1/agents/run-a/builder';
const [working] = sample.task.crew.map((section) => section.agents[0]!);

const agent: AgentPageView = {
  agent: working!,
  crew: [],
  circles: null,
  session: sample.session,
  thread: {
    ...sample.thread,
    blocks: [
      { type: 'order', id: 'o', title: 'Order from planner', text: 'Write the **page**.', agent: { execution: 'run-a', agent: 'planner' }, stamp: '10:04' },
      {
        type: 'work',
        id: 'w1',
        title: '1 file read',
        failed: null,
        cut: false,
        lines: [{ kind: 'read', verb: 'Reads', what: 'price.ts', note: '96 lines', state: 'done' }],
      },
      { type: 'theirs', id: 't', author: 'builder', agent: { execution: 'run-a', agent: 'builder' }, stamp: '10:05', text: 'I am on it.', images: [] },
      {
        type: 'work',
        id: 'w2',
        title: '1 command',
        failed: '1 failed',
        cut: true,
        lines: [{ kind: 'run', verb: 'Runs', what: 'npm test', note: null, state: 'failed' }],
      },
    ],
  },
};

function Page() {
  return screenFor(useRoute());
}

function open(hash: string, over: Record<string, Route> = {}) {
  const sent = gateway({
    'GET /api/tasks/t1': sample.task,
    'GET /api/tasks/t1/thread': sample.thread,
    'GET /api/tasks/t1/agents/run-a/builder': agent,
    ...over,
  });
  location.hash = hash;
  const { container } = draw(<Page />);
  return { sent, container };
}

const link = (name: string | RegExp) => screen.getByRole('link', { name });
const task = (over: Partial<TaskView>): Record<string, Route> => ({ 'GET /api/tasks/t1': { ...sample.task, ...over } });

describe('the header of a task', () => {
  it('has its title at once when the Board already said it', async () => {
    const routes = { 'GET /api/board': sample.board, 'GET /api/tasks/t1': new Promise<Response>(() => {}) };
    gateway(routes);
    location.hash = '#/';
    draw(<Page />);
    const [row] = sample.board.groups.flatMap((group) => group.rows);
    await screen.findByText(sample.board.title);
    act(() => go(`#/tasks/${row!.id}`));
    await screen.findByRole('heading', { level: 1, name: row!.title });
  });

  it('says how far it is, and opens the steps', async () => {
    const { container } = open('#/tasks/t1');
    const steps = await screen.findByRole('button', { name: /Step 2 of 3.*Build/ });
    expect(container.querySelector('.th-going')).not.toBeNull();
    expect(container.querySelector('.th-yours')).toBeNull();
    expect(container.querySelectorAll('.th-bar i')).toHaveLength(3);
    fireEvent.click(steps);
    const sheet = within(screen.getByRole('dialog', { name: 'Step 2 of 3' }));
    expect(sheet.getAllByRole('listitem')).toHaveLength(3);
    sheet.getByText('1 of 3 done');
    fireEvent.click(sheet.getByRole('button', { name: 'Close' }));
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('turns yellow when the task waits for the human, or stopped', async () => {
    const { container } = open('#/tasks/t1', task({ can_resume: true, can_pause: false }));
    await screen.findByRole('button', { name: /Your turn.*Step 2 of 3/ });
    expect(container.querySelector('.th-yours')).not.toBeNull();
  });

  it('has no colour once the task is over', async () => {
    const { container } = open('#/tasks/t1', task({ tone: 'quiet', can_pause: false }));
    await screen.findByRole('button', { name: /Step 2 of 3/ });
    expect(container.querySelector('.th-quiet')).not.toBeNull();
  });

  it('says what to do about a stopped task, and does it', async () => {
    const { sent } = open('#/tasks/t1', { ...task({ can_resume: true, can_pause: false, ask: null, questions: [] }), 'POST /api/tasks/t1/control': null });
    const card = (await screen.findByRole('heading', { name: 'This task is stopped' })).closest('section')!;
    fireEvent.click(within(card).getByRole('button'));
    await waitFor(() => expect(sent.filter((call) => call.path === '/api/tasks/t1/control')).toHaveLength(1));
  });
});

describe('the views of a task', () => {
  it('open one at a time, each at its own address', async () => {
    open('#/tasks/t1');
    await screen.findByText('Writing CSS, 2 min');
    expect(link('Summary').getAttribute('aria-current')).toBe('page');
    expect(screen.queryByText('The plan')).toBeNull();
    fireEvent.click(link('File'));
    await screen.findByText('The plan');
    screen.getByText('A clearer pricing page.');
    expect(screen.queryByText('Writing CSS, 2 min')).toBeNull();
  });

  it('list the agents by what they do, and each one opens', async () => {
    const measure = vi.spyOn(performance, 'measure');
    open('#/tasks/t1/agents');
    await screen.findByRole('heading', { name: /^At work/ });
    screen.getByRole('heading', { name: /^Over/ });
    expect(link(/^planner/).getAttribute('href')).toBe('#/tasks/t1/agents/run-a/planner');
    fireEvent.click(link(/^builder/));
    await screen.findByText('Order from planner');
    await waitFor(() => expect(measure).toHaveBeenCalledWith('honeypot.agent.paint', expect.objectContaining({
      detail: expect.objectContaining({ cached: false, read: expect.objectContaining({ decoded: expect.any(Number) }) }),
    })));
    measure.mockRestore();
  });

  it('lead from what an agent says to its page', async () => {
    open('#/tasks/t1/thread');
    expect((await screen.findByRole('link', { name: 'builder' })).getAttribute('href')).toBe(BUILDER);
  });
});

/** The box that scrolls, with a size: jsdom draws nothing. */
function pageBox() {
  const box = document.querySelector<HTMLElement>('[data-scroll]')!;
  Object.defineProperty(box, 'clientHeight', { value: 600, configurable: true });
  Object.defineProperty(box, 'scrollHeight', { value: 3000, configurable: true });
  box.scrollTop = 2400;
  fireEvent.scroll(box);
  return box;
}

function goTo(box: HTMLElement, top: number) {
  box.scrollTop = top;
  fireEvent.scroll(box);
}

describe('the page of an agent', () => {
  it('offers to ask again when what came before does not arrive', async () => {
    const path = '/api/tasks/t1/agents/run-a/builder';
    const recent = { ...agent, thread: { ...agent.thread, cut: true, blocks: agent.thread.blocks.slice(2) } };
    let reads = 0;
    open(BUILDER, { [`GET ${path}`]: () => (++reads === 1 ? recent : reads === 2 ? [500, { error: 'x' }] : agent) });
    await screen.findByText('I am on it.');
    const box = pageBox();
    goTo(box, 300);
    fireEvent.click(await screen.findByRole('button', { name: 'Load earlier messages' }));
    await screen.findByText('Order from planner');
  });

  it('opens before reading the task and reads what came before as the reader goes up, without duplicates', async () => {
    const path = '/api/tasks/t1/agents/run-a/builder';
    const recent = { ...agent, thread: { ...agent.thread, cut: true, blocks: agent.thread.blocks.slice(2) } };
    let reads = 0;
    const { sent } = open(BUILDER, { [`GET ${path}`]: () => ++reads === 1 ? recent : agent });
    expect(sent.map((call) => call.path)).toEqual([path]);
    await screen.findByText('I am on it.');
    expect(screen.queryByText('Order from planner')).toBeNull();
    await screen.findByRole('link', { name: 'planner' });
    const first = screen.getByText('I am on it.');
    const request = vi.spyOn(globalThis, 'fetch');
    const box = pageBox();
    goTo(box, 2000);
    expect(request).not.toHaveBeenCalled();
    goTo(box, 300);
    // Asked once, however long they go on.
    goTo(box, 200);
    await screen.findByText('Order from planner');
    expect(screen.getByText('I am on it.')).toBe(first);
    expect(screen.queryByText(/^Earlier messages/)).toBeNull();
    expect(request.mock.calls.filter(([url]) => String(url).startsWith(`${path}?full=true&`))).toHaveLength(1);
    request.mockRestore();
  });

  it('shows its order, what it says and what it did, the latest unfolded', async () => {
    open(BUILDER);
    await screen.findByRole('heading', { name: 'builder' });
    screen.getByText('Order from planner');
    screen.getByText('I am on it.');
    // It is already open: its name leads nowhere.
    expect((await screen.findByRole('link', { name: 'builder' })).getAttribute('aria-current')).toBe('page');
    const before = screen.getByRole('button', { name: '1 file read' });
    expect(before.getAttribute('aria-expanded')).toBe('false');
    expect(screen.getByRole('button', { name: /1 command.*1 failed/ }).getAttribute('aria-expanded')).toBe('true');
    fireEvent.click(before);
    expect(before.getAttribute('aria-expanded')).toBe('true');
  });

  it('says once that it waits, and leads to where to answer', async () => {
    const asks = { ...agent, agent: { ...agent.agent, state: 'asks' as const, line: 'Waits for your answer' } };
    open(BUILDER, { ...task({ questions: [sample.asked], crew: [{ ...sample.task.crew[0]!, agents: [asks.agent] }] }), 'GET /api/tasks/t1/agents/run-a/builder': asks });
    expect((await screen.findByRole('link', { name: 'Answer' })).getAttribute('href')).toBe('#/tasks/t1');
    expect(screen.getAllByText(/Waits for your answer/)).toHaveLength(1);
  });

  it('writes to that agent, not to the task', async () => {
    const { sent } = open(BUILDER, { 'POST /api/tasks/t1/agents/run-a/builder/messages': null });
    fireEvent.change(await screen.findByRole('textbox', { name: 'Write to builder' }), { target: { value: 'Keep it short' } });
    fireEvent.click(screen.getByRole('button', { name: 'Send' }));
    await waitFor(() => expect(sent.filter((call) => call.path.endsWith('/builder/messages'))).toHaveLength(1));
    expect(sent.some((call) => call.path === '/api/tasks/t1/messages')).toBe(false);
  });

  it('says why nothing can be written to an agent that has not started', async () => {
    open(BUILDER, { 'GET /api/tasks/t1/agents/run-a/builder': { ...agent, thread: { ...agent.thread, can_write: false } } });
    await screen.findByText(/has not started yet/);
    expect(screen.queryByRole('textbox')).toBeNull();
  });
});

describe('the latest request', () => {
  it('folds stages and history, and loads evidence only when its step opens', async () => {
    const evidence = '/api/tasks/t1/request-steps/run-a/builder/12';
    const { sent } = open('#/tasks/t1', {
      ...task({
        request_standing: {
          title: 'Where it stands', when: '10:24', running: true, waiting: false,
          lines: [['Request', 'Change the menu'], ['Done', 'Cards can fold'], ['Now', 'Check the menu'], ['Awaits', 'Nothing from you']],
          now_detail: 'step 2 of 2, for 3 min',
          stages: 'The steps · 1 of 2 done',
          steps: [{ title: 'Edit the cards', detail: 'Cards can fold', duration: '8 min', done: true, marker: '✓',
            link: { execution: 'run-a', agent: 'builder', seq: '12' } }],
          history: 'Earlier requests · 1', earlier: [['Change the title', '2 steps', 'Title changed']], team: [],
        },
      }),
      [`GET ${evidence}`]: { evidence: [['Changed', 'cards.tsx']] },
    });
    const pane = (await screen.findByText('Change the menu')).closest('section')!;
    const folds = pane.querySelectorAll('details');
    expect(folds).toHaveLength(3);
    expect([...folds].every((fold) => !fold.open)).toBe(true);
    fireEvent.click(folds[0]!.querySelector('summary')!);
    expect(folds[0]!.open).toBe(true);
    expect(sent.some((call) => call.path === evidence)).toBe(false);
    fireEvent.click(folds[1]!.querySelector('summary')!);
    expect(await within(pane).findByText('cards.tsx')).toBeTruthy();
    expect(sent.filter((call) => call.path === evidence)).toHaveLength(1);
    expect(folds[2]!.open).toBe(false);
  });
});
