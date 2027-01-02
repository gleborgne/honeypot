// Fetch, idempotency keys, confirmation, reconnection, Markdown safety and the catalogs.

import { readdirSync, readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { describe, expect, it, vi } from 'vitest';
import { answer } from '../api/answer';
import { ApiError, get, post, Unreachable } from '../api/http';
import type { NamedView } from '../live/followed';
import { BACKOFF_MS, CONNECT_MS, FIRST_MS, Live, SILENCE_MS, type SocketLike } from '../live/socket';
import { connection, markPaired, pairing } from '../state/connection';
import { draft, edit, submit } from '../state/draft';
import { parseRoute } from '../state/router';
import { renderMarkdown } from '../ui/markdown';
import { gateway, strings } from './gateway';
import { choice } from './samples';

const refusal = (status: number, code: string) => [status, { error: { code, message: code, answered: null } }];

describe('http', () => {
  it('tells a refusal from a PC that does not answer', async () => {
    gateway({ 'GET /api/a': refusal(409, 'already_answered'), 'GET /api/b': 'offline', 'GET /api/c': refusal(503, 'service_down'), 'GET /api/session': 'offline' });
    await expect(get('/api/a')).rejects.toBeInstanceOf(ApiError);
    expect(connection.get().online).toBe(true);
    await expect(get('/api/b')).rejects.toBeInstanceOf(Unreachable);
    expect(connection.get().online).toBe(false);
    await expect(get('/api/c')).rejects.toBeInstanceOf(Unreachable);
  });

  it('marks a paired phone as revoked when the PC no longer knows it', async () => {
    gateway({ 'GET /api/a': refusal(401, 'not_paired') });
    markPaired();
    await expect(get('/api/a')).rejects.toThrow();
    expect(pairing.get()).toBe('revoked');
  });

  it('writes JSON', async () => {
    const sent = gateway({});
    await post('/api/unpair');
    expect(sent).toEqual([{ method: 'POST', path: '/api/unpair', body: {} }]);
  });
});

describe('second confirmation', () => {
  const risky = choice('allow', 'Allow', { confirm: { title: 't', text: 'x', button: 'b' } });
  const required = () => new ApiError(409, { code: 'confirmation_required', message: '', answered: null });

  it('sends nothing when the human says no', async () => {
    const send = vi.fn();
    await expect(answer({ choice: risky, send, ask: async () => false })).resolves.toBe('cancelled');
    expect(send).not.toHaveBeenCalled();
  });

  it('says confirmed only after a yes', async () => {
    const send = vi.fn(async () => {});
    await answer({ choice: risky, send, ask: async () => true });
    expect(send).toHaveBeenCalledWith({ kind: 'allow', text: null, seen: null, confirmed: true });
  });

  it('asks when the PC asks for it, then sends again', async () => {
    const send = vi.fn().mockRejectedValueOnce(required()).mockResolvedValue(undefined);
    const ask = vi.fn(async () => true);
    await expect(answer({ choice: choice('allow', 'Allow'), send, ask })).resolves.toBe('sent');
    expect(ask).toHaveBeenCalledWith(null);
    expect(send.mock.calls.map(([body]) => body.confirmed)).toEqual([false, true]);
  });
});

describe('drafts', () => {
  it('keeps the text and the key when a send fails, and changes the key with the text', async () => {
    const store = draft('x');
    edit(store, { text: 'hello' });
    const keys: string[] = [];
    const fail = async (key: string) => {
      keys.push(key);
      throw new Unreachable();
    };
    await submit(store, fail, () => 'no');
    await submit(store, fail, () => 'no');
    expect(store.get()).toMatchObject({ text: 'hello', error: 'no', sending: false });
    expect(keys[1]).toBe(keys[0]);
    edit(store, { text: 'hello!' });
    await submit(store, fail, () => 'no');
    expect(keys[2]).not.toBe(keys[0]);
    await submit(store, async () => 1, () => 'no');
    expect(store.get().text).toBe('');
  });
});

describe('live', () => {
  function setup() {
    vi.useFakeTimers();
    const sockets: SocketLike[] = [];
    const handlers = { changed: vi.fn(), views: vi.fn((): NamedView[] => []), patched: vi.fn(() => ''), stale: vi.fn(), revoked: vi.fn(), down: vi.fn() };
    const live = new Live(() => {
      const socket: SocketLike = { onopen: null, onmessage: null, onclose: null, send: vi.fn(), close: vi.fn() };
      sockets.push(socket);
      return socket;
    }, handlers);
    live.start();
    return { sockets, handlers, live };
  }

  it('backs off, then reads again once back', () => {
    const { sockets, handlers } = setup();
    sockets[0]?.onopen?.();
    sockets[0]?.onclose?.();
    vi.advanceTimersByTime(BACKOFF_MS[0]!);
    sockets[1]?.onclose?.();
    vi.advanceTimersByTime(BACKOFF_MS[1]! - 1);
    expect(sockets).toHaveLength(2);
    vi.advanceTimersByTime(1);
    sockets[2]?.onopen?.();
    expect(handlers.changed).toHaveBeenCalledTimes(2);
    expect(handlers.down).toHaveBeenCalledTimes(2);
  });

  it('goes on with the same connection when another task is shown', async () => {
    const { sockets, live } = setup();
    live.watch('a');
    // Opened before the task was known: it is told once it can be.
    sockets[0]?.onopen?.();
    live.watch('a');
    live.watch('b');
    await Promise.resolve();
    live.watch();
    await Promise.resolve();
    expect(sockets).toHaveLength(1);
    const said = vi.mocked(sockets[0]!.send).mock.calls.map(([text]) => JSON.parse(text).watch);
    expect(said).toEqual(['a', 'b', null]);
  });

  it('does not read twice a screen that opens with its connection', () => {
    const { sockets, handlers, live } = setup();
    live.stop();
    live.start(true);
    sockets[1]?.onopen?.();
    expect(handlers.changed).not.toHaveBeenCalled();
    // A later connection may have missed something.
    sockets[1]?.onclose?.();
    vi.advanceTimersByTime(BACKOFF_MS[0]!);
    sockets[2]?.onopen?.();
    expect(handlers.changed).toHaveBeenCalledOnce();
  });

  it('reads again when the first connection was slow', () => {
    const { sockets, handlers, live } = setup();
    live.stop();
    live.start(true);
    vi.advanceTimersByTime(FIRST_MS);
    sockets[1]?.onopen?.();
    expect(handlers.changed).toHaveBeenCalledOnce();
  });

  it('names what is on screen and says which version it holds after each change', () => {
    const { sockets, handlers, live } = setup();
    handlers.views.mockReturnValue([{ path: '/api/board', tag: 'a' }]);
    sockets[0]?.onopen?.();
    handlers.changed.mockClear();
    const said = () => vi.mocked(sockets[0]!.send).mock.calls.map(([text]) => JSON.parse(text));
    expect(said()).toEqual([{ watch: null, views: [{ path: '/api/board', tag: 'a' }] }]);
    handlers.patched.mockReturnValue('b');
    sockets[0]?.onmessage?.({ data: JSON.stringify({ type: 'view', path: '/api/board', base: 'a', tag: 'b', patch: [] }) });
    expect(handlers.patched).toHaveBeenCalledWith('/api/board', 'a', 'b', []);
    expect(said()[1]).toEqual({ got: { path: '/api/board', tag: 'b' } });
    expect(handlers.changed).not.toHaveBeenCalled();
    sockets[0]?.onmessage?.({ data: '{"type":"stale","path":"/api/board"}' });
    expect(handlers.stale).toHaveBeenCalledWith('/api/board');
    live.stop();
  });

  it('gives up a connection that does not open', () => {
    const { sockets, handlers, live } = setup();
    vi.advanceTimersByTime(CONNECT_MS);
    expect(handlers.down).toHaveBeenCalledOnce();
    vi.advanceTimersByTime(BACKOFF_MS[0]!);
    expect(sockets).toHaveLength(2);
    live.stop();
  });

  it('drops a silent connection', () => {
    const { sockets, handlers } = setup();
    sockets[0]?.onopen?.();
    sockets[0]?.onmessage?.({ data: '{"type":"ping"}' });
    vi.advanceTimersByTime(SILENCE_MS);
    expect(handlers.down).toHaveBeenCalledOnce();
    expect(sockets[0]?.close).toHaveBeenCalled();
  });

  it('stops when revoked, and connects at once when woken', () => {
    const { sockets, handlers, live } = setup();
    live.wake();
    expect(sockets).toHaveLength(2);
    sockets[1]?.onmessage?.({ data: '{"type":"revoked"}' });
    expect(handlers.revoked).toHaveBeenCalledOnce();
    vi.advanceTimersByTime(SILENCE_MS * 2);
    expect(sockets).toHaveLength(2);
  });
});

describe('markdown', () => {
  it('never lets markup, scripts or pictures from elsewhere through', () => {
    const html = renderMarkdown(
      '<img src=x onerror=alert(1)> <script>alert(1)</script>\n\n[a](javascript:alert(1)) [b](data:text/html,x) ![c](https://e.test/c.png) [d](file:///c:/x) [e](/api/unpair)',
    );
    const box = document.createElement('div');
    box.innerHTML = html;
    expect(box.querySelector('img, script')).toBeNull();
    // A picture from elsewhere leaves its words only; no other address becomes a link at all.
    expect(box.querySelectorAll('a')).toHaveLength(0);
    expect(box.textContent).toContain('c ');
  });

  it('shows the pictures of the gateway and no other path of this origin', () => {
    const box = document.createElement('div');
    box.innerHTML = renderMarkdown(
      '![one](/api/images/task/t-1/a.png) ![two](/api/images/../unpair) ![three](/api/images/%2e%2e/board) ![four](//e.test/x.png)',
    );
    // No `src`: they are read with the key of the phone.
    expect([...box.querySelectorAll('img')].map((image) => [image.getAttribute('src'), image.dataset.private])).toEqual([[null, '/api/images/task/t-1/a.png']]);
  });

  it('scrolls a table alone, and marks the lines of a change', () => {
    const box = document.createElement('div');
    box.innerHTML = renderMarkdown('| a | b |\n|---|---|\n| 1 | 2 |\n\n```diff\n@@ x\n-old <b>\n+new\n same\n```');
    expect(box.querySelector('.table-scroll > table')).not.toBeNull();
    expect([...box.querySelectorAll('.diff span')].map((line) => [line.className, line.textContent])).toEqual([
      ['line-hunk', '@@ x\n'],
      ['line-removed', '-old <b>\n'],
      ['line-added', '+new\n'],
      ['line-context', ' same\n'],
    ]);
  });

  it('draws a diagram only once its block is closed', () => {
    const diagrams = (text: string) => {
      const box = document.createElement('div');
      box.innerHTML = renderMarkdown(text);
      return box.querySelectorAll('.diagram').length;
    };
    expect(diagrams('```mermaid\nflowchart TD\n A --> B\n```')).toBe(1);
    expect(diagrams('- point\n\n  ```mermaid\n  pie\n  ```')).toBe(1);
    expect(diagrams('```mermaid\nflowchart TD\n A -->')).toBe(0);
    expect(diagrams('```ts\nlet a\n```')).toBe(0);
  });

  it('opens web links apart and keeps links to a screen', () => {
    const box = document.createElement('div');
    box.innerHTML = renderMarkdown('[web](https://example.test) [task](#/tasks/1)');
    const [web, screen] = box.querySelectorAll('a');
    expect(web?.getAttribute('rel')).toBe('noopener noreferrer');
    expect(web?.getAttribute('target')).toBe('_blank');
    expect(screen?.getAttribute('target')).toBeNull();
  });
});

describe('routes', () => {
  it('reads the hash, and nothing else from it', () => {
    expect(parseRoute('#/tasks/a%20b/documents/plan.md')).toEqual({ name: 'document', id: 'a b', document: 'plan.md', version: null });
    expect(parseRoute('#/tasks/t1/documents/plan.md/versions/2')).toEqual({ name: 'document', id: 't1', document: 'plan.md', version: 2 });
    expect(parseRoute('#/tasks/t1/documents/plan.md/compare/1')).toEqual({ name: 'compare', id: 't1', document: 'plan.md', from: 1 });
    expect(parseRoute('#/nowhere')).toEqual({ name: 'board' });
  });
});

describe('catalogs', () => {
  const sources = (folder: string): string[] =>
    readdirSync(folder, { withFileTypes: true }).flatMap((entry) => {
      const path = join(folder, entry.name);
      if (entry.isDirectory()) return entry.name === 'test' ? [] : sources(path);
      return /\.tsx?$/.test(entry.name) ? [path] : [];
    });

  it('hold every key the page asks for, in both languages', () => {
    const used = new Set<string>();
    for (const file of sources(resolve(process.cwd(), 'src'))) {
      const code = readFileSync(file, 'utf8');
      for (const found of code.matchAll(/['"]((?:common|offline|nav|board|request|answered|confirm|task|step|thread|write|diff|chats|projects|plan|accounts|new|pair|revoked|settings|logbook|question|document|compare|story)\.[a-z_]+)['"]/g)) {
        used.add(found[1]!);
      }
    }
    expect(used.size).toBeGreaterThan(100);
    for (const lang of ['en', 'fr'] as const) {
      const missing = [...used].filter((key) => !strings[lang][key] && !strings[lang][`${key}.one`]);
      expect(missing, lang).toEqual([]);
    }
    expect(Object.keys(strings.fr).sort()).toEqual(Object.keys(strings.en).sort());
  });
});
