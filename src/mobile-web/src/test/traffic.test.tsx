import { act } from '@testing-library/react';
import { expect, it, vi } from 'vitest';
import { get } from '../api/http';
import { useResource } from '../state/resource';
import { App } from '../app';
import type { SocketLike } from '../live/socket';
import { draw, gateway } from './gateway';
import * as sample from './samples';

it('counts reads while viewing a summary, away and returning', async () => {
  vi.useFakeTimers();
  location.hash = '#/tasks/t1';
  const sockets: SocketLike[] = [];
  vi.stubGlobal('WebSocket', class {
    constructor() { sockets.push(this as unknown as SocketLike); }
    close() {}
  });
  const sent = gateway({
    'GET /api/session': {},
    'GET /api/tasks/t1': sample.task,
    'GET /api/tasks/t1/thread': sample.thread,
  });
  const reads = () => sent.filter(c => c.method === 'GET' && c.path.startsWith('/api/tasks/t1')).length;
  const wait = (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
  const visibility = vi.spyOn(document, 'visibilityState', 'get');
  const show = (state: DocumentVisibilityState) => {
    visibility.mockReturnValue(state);
    act(() => { document.dispatchEvent(new Event('visibilitychange')); });
  };
  try {
    draw(<App />);
    await wait(10);
    const socket = sockets.at(-1)!;
    socket.onopen?.();
    await wait(300);
    for (const state of ['visible', 'hidden'] as const) {
      if (state === 'hidden') show(state);
      const start = reads();
      for (let i = 0; i < 40; i++) {
        socket.onmessage?.({ data: '{"type":"changed"}' });
        await wait(1500);
      }
      expect(reads() - start).toBe(state === 'visible' ? 40 : 0);
    }
    const before = reads();
    show('visible');
    await wait(10);
    sockets.at(-1)!.onopen?.();
    await wait(300);
    expect(reads() - before).toBe(1);
    for (let i = 0; i < 2; i++) {
      sockets.at(-1)!.onmessage?.({ data: '{"type":"revision","revision":1}' });
      await wait(300);
    }
    expect(reads() - before).toBe(2);
    expect(sent.some(c => c.path.endsWith('/thread'))).toBe(false);
  } finally {
    visibility.mockRestore();
  }
});

it('shares a single backoff across readers and stops probing when hidden', async () => {
  vi.useFakeTimers();
  const visibility = vi.spyOn(document, 'visibilityState', 'get');
  const sent = gateway({
    'GET /api/session': 'offline',
    'GET /api/a': 'offline',
    'GET /api/b': 'offline',
  });
  const wait = (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
  function Pair() {
    useResource('a', () => get('/api/a'));
    useResource('b', () => get('/api/b'));
    return null;
  }
  try {
    draw(<Pair />);
    await wait(60_000);
    const calls = sent.length;
    expect(sent.filter(c => c.path === '/api/session').length).toBeLessThanOrEqual(6);
    expect(sent.filter(c => c.path === '/api/a')).toHaveLength(3);
    visibility.mockReturnValue('hidden');
    await wait(60_000);
    expect(sent).toHaveLength(calls);
  } finally {
    visibility.mockRestore();
  }
});

it('reuses the in-memory view only after validation by the paired gateway', async () => {
  const fetcher = vi.fn()
    .mockResolvedValueOnce(Response.json({ title: 'here' }, { headers: { ETag: '"v1"' } }))
    .mockResolvedValueOnce(new Response(null, { status: 304 }));
  vi.stubGlobal('fetch', fetcher);
  const first = await get('/api/board');
  expect(await get('/api/board')).toBe(first);
  expect(fetcher.mock.calls[1]?.[1].headers.get('If-None-Match')).toBe('"v1"');
});
