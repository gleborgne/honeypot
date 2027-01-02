// A PC that is slow, or that loses one call, is not a PC that is away: the page says so, and does
// not go back and forth between the two.

import { act, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { screenFor } from '../app';
import { Busy, get, hurry, patience, post, Unreachable } from '../api/http';
import { connection } from '../state/connection';
import { useResource } from '../state/resource';
import { parseRoute } from '../state/router';
import { draw, gateway, strings } from './gateway';
import * as sample from './samples';

const down = [503, { error: { code: 'service_down', message: 'down', answered: null } }];
const again = patience.again;

/** Every "online" the page went through. */
let seen: boolean[] = [];
let stop = () => {};
beforeEach(() => {
  patience.again = 30;
  seen = [];
  stop = connection.subscribe(() => {
    const { online } = connection.get();
    if (online !== (seen.at(-1) ?? true)) seen.push(online);
  });
});
afterEach(() => {
  patience.again = again;
  stop();
});

const wait = (ms: number) => act(() => new Promise((resolve) => setTimeout(resolve, ms)));

function Two() {
  const a = useResource('a', () => get<string>('/api/a'));
  const b = useResource('b', () => get<string>('/api/b'));
  return (
    <p>
      {a.data ?? '-'} {b.data ?? '-'} {String(b.fresh)}
    </p>
  );
}

describe('the connection', () => {
  it('forgives a read the network lost', async () => {
    let tries = 0;
    const sent = gateway({ 'GET /api/a': () => (++tries === 1 ? 'offline' : 'here') });
    await expect(get('/api/a')).resolves.toBe('here');
    expect(sent).toHaveLength(2);
    expect(seen).toEqual([]);
  });

  it('does not wait for its next try once the network is back', async () => {
    const before = patience.retries;
    patience.retries = [60_000];
    let tries = 0;
    gateway({ 'GET /api/a': () => (++tries === 1 ? 'offline' : 'here') });
    const read = get('/api/a');
    await wait(0);
    hurry();
    await expect(read).resolves.toBe('here');
    patience.retries = before;
  });

  it('does not come and go when one part of a screen cannot be read', async () => {
    const sent = gateway({ 'GET /api/a': 'A', 'GET /api/b': down });
    render(<Two />);
    await wait(300);
    screen.getByText('A - false');
    expect(seen).toEqual([]);
    // What was read well is left alone; what failed is asked again.
    expect(sent.filter((call) => call.path === '/api/a')).toHaveLength(1);
    expect(sent.filter((call) => call.path === '/api/b').length).toBeGreaterThan(3);
  });

  it('comes back by itself, once', async () => {
    let away = true;
    const route = (data: string) => () => (away ? 'offline' : data);
    gateway({ 'GET /api/a': route('A'), 'GET /api/b': route('B'), 'GET /api/session': route('S') });
    render(<Two />);
    await waitFor(() => expect(seen).toEqual([false]));
    away = false;
    await screen.findByText('A B true');
    await wait(100);
    expect(seen).toEqual([false, true]);
  });

  it('reads again what was asked before the cut and answered after it', async () => {
    let answerA = (_: Response) => {};
    let away = true;
    const sent = gateway({
      'GET /api/a': () => (away ? new Promise<Response>((resolve) => (answerA = resolve)) : 'new'),
      'GET /api/b': () => (away ? 'offline' : 'B'),
      'GET /api/session': 'offline',
    });
    render(<Two />);
    await waitFor(() => expect(seen).toEqual([false]));
    away = false;
    await act(async () => answerA(Response.json('old')));
    await screen.findByText('new B true');
    expect(sent.filter((call) => call.path === '/api/a')).toHaveLength(2);
  });

  it('is said to be back even if the one thing on screen still cannot be read', async () => {
    let session: unknown = 'offline';
    gateway({ 'GET /api/a': down, 'GET /api/session': () => session });
    await expect(get('/api/a')).rejects.toBeInstanceOf(Unreachable);
    session = 'S';
    await expect(get('/api/a')).rejects.toBeInstanceOf(Busy);
    expect(seen).toEqual([false, true]);
  });

  it('is not said to be away when it only takes too long', async () => {
    vi.spyOn(AbortSignal, 'timeout').mockImplementation(() => AbortSignal.abort());
    const sent = gateway({ 'GET /api/a': 'offline', 'GET /api/session': 'S' });
    await expect(get('/api/a')).rejects.toBeInstanceOf(Busy);
    expect(sent.map((call) => call.path)).toEqual(['/api/a', '/api/session']);
    expect(seen).toEqual([]);
    vi.restoreAllMocks();
  });

  it('reads the screen again when the answer to something sent is lost, and sends it once', async () => {
    const sent = gateway({ 'GET /api/a': 'A', 'GET /api/b': 'B', 'POST /api/x': 'offline' });
    render(<Two />);
    await screen.findByText('A B true');
    await act(() => expect(post('/api/x')).rejects.toBeInstanceOf(Unreachable));
    await waitFor(() => expect(sent.filter((call) => call.path === '/api/a')).toHaveLength(2));
    await screen.findByText('A B true');
    expect(sent.filter((call) => call.method === 'POST')).toHaveLength(1);
    expect(seen).toEqual([]);
  });

  it('says that the PC is slow when there is nothing to show yet', async () => {
    gateway({ 'GET /api/board': down });
    draw(screenFor(parseRoute('#/')));
    await screen.findByText(strings.en['offline.busy']!);
    expect(screen.queryByText(strings.en['offline.title']!)).toBeNull();
  });
});

describe('the Board', () => {
  it('lists what was put aside and what is closed', async () => {
    const row = sample.board.groups[0]!.rows[0]!;
    const groups = [
      { kind: 'snoozed' as const, title: 'Snoozed', rows: [{ ...row, id: 'o1', title: 'Old one' }] },
      { kind: 'closed' as const, title: 'Closed', rows: [{ ...row, id: 'c1', title: 'Put away' }] },
    ];
    gateway({ 'GET /api/board': { ...sample.board, groups } });
    draw(screenFor(parseRoute('#/')));
    (await screen.findByRole('button', { name: /Snoozed/ })).click();
    (await screen.findByRole('button', { name: /Closed/ })).click();
    await screen.findByText('Old one');
    await screen.findByText('Put away');
  });
});
