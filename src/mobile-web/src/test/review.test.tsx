// One test per thing that went wrong, or could: what is answered is what was shown, a write is
// never repeated as something else, and nothing is lost on the way.

import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { App, eventsSocket, screenFor } from '../app';
import { setDeviceKey } from '../api/http';
import { BOOTSTRAP } from '../i18n/bootstrap';
import { Live, type SocketLike } from '../live/socket';
import { connection } from '../state/connection';
import { addPictures, draft, edit, submit } from '../state/draft';
import { invalidate, refresh, useResource } from '../state/resource';
import { parseRoute } from '../state/router';
import { ARM_MS } from '../ui/sheet';
import { draw, gateway, strings, type Route, type Sent } from './gateway';
import * as sample from './samples';

const refusal = (status: number, code: string, message = code) => [status, { error: { code, message, answered: null } }];

const routes: Record<string, Route> = {
  'GET /api/board': sample.board,
  'GET /api/requests/r1': sample.permission,
  'GET /api/requests/r2': sample.question,
  'GET /api/requests/r3': sample.review,
  'GET /api/requests/r3/diff': sample.diff,
  'GET /api/tasks/t1': sample.task,
  'GET /api/tasks/t1/thread': sample.thread,
  'GET /api/projects/p1/chats': [sample.chat.row],
  'GET /api/chats/c1': sample.chat,
  'GET /api/new-task': sample.newTaskChoices,
  'GET /api/tasks/t1/runners': sample.newTaskChoices.projects[0]!.runners,
};

function open(hash: string, extra: Record<string, Route> = {}) {
  const sent = gateway({ ...routes, ...extra });
  location.hash = hash;
  return { sent, view: draw(screenFor(parseRoute(hash))) };
}

const button = (name: string | RegExp) => screen.getByRole<HTMLButtonElement>('button', { name });
const writes = (sent: Sent[]) => sent.filter((call) => call.method === 'POST' && !/\/(opened|present)$/.test(call.path));
const read = async (act_: () => void = refresh) => {
  await act(async () => {
    act_();
    await new Promise((done) => setTimeout(done, 0));
  });
};
/** Runs what opens a sheet, then waits past the time its dangerous button ignores taps. */
function armed(tap: () => void) {
  vi.useFakeTimers();
  tap();
  act(() => vi.advanceTimersByTime(ARM_MS));
  vi.useRealTimers();
}

const quickCard = { ...sample.permissionCard, quick: true };

describe('the key of the phone', () => {
  const paired = { session: { device_name: 'iPhone', secure: false, version: '0.2.0' }, key: 'k'.repeat(43) };

  it('is kept at pairing and goes with every request and the socket', async () => {
    const sent = gateway({ ...routes, 'GET /api/session': refusal(401, 'not_paired'), 'POST /api/pair': paired });
    draw(<App />);
    fireEvent.change(await screen.findByLabelText('Code from the PC'), { target: { value: '123456' } });
    const protocols: unknown[] = [];
    vi.stubGlobal(
      'WebSocket',
      class {
        constructor(_url: string, offered: string[]) {
          protocols.push(offered);
        }
        close() {}
      },
    );
    fireEvent.click(button('Pair'));
    await screen.findByRole('heading', { name: sample.board.title });
    const board = sent.find((call) => call.path === '/api/board');
    expect(board?.headers?.['X-HP-Key']).toBe(paired.key);
    expect(protocols[0]).toEqual(['hp', `key.${paired.key}`]);
  });

  it('is offered by no socket before pairing', () => {
    const offered: unknown[] = [];
    vi.stubGlobal(
      'WebSocket',
      class {
        constructor(_url: string, protocols: string[]) {
          offered.push(protocols);
        }
      },
    );
    eventsSocket();
    expect(offered).toEqual([['hp']]);
  });

  it('goes with the read of a picture, which is shown from a local address', async () => {
    setDeviceKey('secret');
    const picture = { url: '/api/images/task/t1/a.png', name: 'a.png' };
    const thread = { ...sample.thread, blocks: [{ type: 'theirs', id: '9', author: 'builder', stamp: '10:07', text: '![shot](/api/images/task/t1/b.png)', images: [picture] }] };
    const { sent } = open('#/tasks/t1/thread', {
      'GET /api/tasks/t1/thread': thread,
      'GET /api/images/task/t1/a.png': () => new Response('png'),
      'GET /api/images/task/t1/b.png': () => new Response('png'),
    });
    await waitFor(() => expect(document.querySelectorAll('img[src^="blob:"]')).toHaveLength(2));
    const reads = sent.filter((call) => call.path.startsWith('/api/images/'));
    expect(reads.map((call) => call.headers?.['X-HP-Key'])).toEqual(['secret', 'secret']);
  });
});

describe('the Board', () => {
  const two = { ...sample.board, requests: [quickCard, { ...quickCard, id: 'r9', task: 't9', task_title: 'Second one' }] };

  it('takes a tap right after the cards moved for the second of a double tap', async () => {
    let shown = two;
    const { sent } = open('#/', { 'GET /api/board': () => shown });
    await screen.findByText('Second one');
    const allows = () => screen.getAllByRole<HTMLButtonElement>('button', { name: 'Allow' });
    vi.useFakeTimers({ toFake: ['Date'] });
    fireEvent.click(allows()[0]!);
    shown = { ...two, groups: [], requests: [two.requests[1]!] };
    await read();
    await waitFor(() => expect(allows()).toHaveLength(1));
    fireEvent.click(allows()[0]!);
    expect(writes(sent)).toHaveLength(1);
    vi.advanceTimersByTime(ARM_MS);
    fireEvent.click(allows()[0]!);
    expect(writes(sent)).toHaveLength(2);
  });

  it('answers nothing from a board read before a cut', async () => {
    let down = false;
    open('#/', { 'GET /api/board': () => (down ? new Promise(() => {}) : two) });
    await screen.findByText('Second one');
    const allow = () => screen.getAllByRole<HTMLButtonElement>('button', { name: 'Allow' })[0]!;
    expect(allow().disabled).toBe(false);
    down = true;
    await read(invalidate);
    expect(allow().disabled).toBe(true);
  });

  it('does not offer to handle all while the search hides some', async () => {
    open('#/', { 'GET /api/board': two });
    await screen.findByRole('link', { name: /Handle all/ });
    fireEvent.click(button('Search'));
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'Second' } });
    expect(screen.queryByRole('link', { name: /Handle all/ })).toBeNull();
  });
});

describe('a review', () => {
  const changed = { ...sample.review, review: { ...sample.review.review!, seen: 'def456' } };

  it('is not approved after the code changed, until the changes are opened again', async () => {
    let view = sample.review;
    let diff = sample.diff;
    const extra = { 'GET /api/requests/r3': () => view, 'GET /api/requests/r3/diff': () => diff };
    const first = open('#/requests/r3', extra);
    await screen.findByText('The reviewer approves');
    view = changed;
    diff = { ...sample.diff, seen: 'def456' };
    await read();
    await screen.findByText('The code changed since you looked. Open the changes again to decide.');
    expect(button('Approve').disabled).toBe(true);
    first.view.unmount();

    const reading = draw(screenFor(parseRoute('#/requests/r3/diff')));
    await screen.findByText('src/price.ts');
    reading.unmount();

    draw(screenFor(parseRoute('#/requests/r3')));
    await screen.findByText('The reviewer approves');
    fireEvent.click(button('Approve'));
    await screen.findByText('Approved.');
    expect(writes(first.sent)[0]?.body).toMatchObject({ kind: 'approve', seen: 'def456' });
  });

  it('keeps the diff being read, and announces a newer one', async () => {
    let diff = sample.diff;
    open('#/requests/r3/diff', { 'GET /api/requests/r3/diff': () => diff });
    await screen.findByText('src/price.ts');
    diff = { ...sample.diff, seen: 'def456', files: [{ ...sample.diff.files[0]!, path: 'src/new.ts' }] };
    await read();
    await screen.findByText('The code changed while you were reading.');
    expect(screen.queryByText('src/new.ts')).toBeNull();
    fireEvent.click(button('Show the new changes'));
    screen.getByText('src/new.ts');
  });

  it('says why the changes cannot be read, and counts no file', async () => {
    const unreadable = { ...sample.review, review: { ...sample.review.review!, unreadable: 'The folder cannot be read.' }, choices: sample.review.choices.map((c) => (c.kind === 'approve' ? { ...c, blocked: 'Nothing to approve.' } : c)) };
    open('#/requests/r3', { 'GET /api/requests/r3': unreadable });
    await screen.findByText('The folder cannot be read.');
    screen.getByText('Nothing to approve.');
    expect(screen.queryByText(/files? changed/)).toBeNull();
    expect(button('Approve').disabled).toBe(true);
  });

  it('shows what was edited by hand, and why the request is held', async () => {
    const edited = {
      ...sample.review,
      card: { ...sample.review.card, held: 'Another task works in this folder.' },
      hand_edits: { title: 'Edited by hand', lines: [{ text: 'src/a.ts', detail: '+2 −1' }], notes: ['Kept in the branch.'], put_aside: 'Asking for changes puts them aside.' },
    };
    open('#/requests/r3', { 'GET /api/requests/r3': edited });
    await screen.findByText('Edited by hand');
    screen.getByText('src/a.ts');
    screen.getByText('Kept in the branch.');
    screen.getByText('Asking for changes puts them aside.');
    // With the buttons it disables, not up in what scrolls away.
    expect(screen.getByText('Another task works in this folder.').closest('.foot')).not.toBeNull();
  });
});

describe('an answer whose response was lost', () => {
  it('is not said not to have been sent', async () => {
    const answered = { code: 'already_answered', message: 'Answered', answered: { sentence: 'Answered at 10:40.' } };
    let tries = 0;
    let back = false;
    open('#/requests/r2', {
      'POST /api/requests/r2/answer': () => (++tries === 1 ? 'offline' : [409, { error: answered }]),
      'GET /api/requests/r2': () => (back && tries > 1 ? [409, { error: answered }] : sample.question),
    });
    fireEvent.click(await screen.findByLabelText('Yearly'));
    fireEvent.click(button('Send the answer'));
    await screen.findByText('No answer from the PC: this may or may not have gone through. Check before trying again.');
    back = true;
    await read(() => connection.set({ online: true, lastSeen: 1 }));
    // Tried again: the PC refuses, which does not say the first one did not arrive.
    fireEvent.click(button('Send the answer'));
    await read();
    await screen.findByText('Answered at 10:40.');
    expect(screen.queryByText('Your answer from here was not sent.')).toBeNull();
  });
});

describe('a task', () => {
  it('sends the run that was shown, and drops the question when another one started', async () => {
    let task = sample.task;
    const { sent } = open('#/tasks/t1/thread', { 'GET /api/tasks/t1': () => task });
    await screen.findByText('I am on it.');
    fireEvent.click(button('Other actions'));
    fireEvent.click(button('End the task'));
    screen.getByRole('dialog', { name: 'End this task?' });
    task = { ...sample.task, execution: 'run-b' };
    await read();
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(writes(sent)).toEqual([]);

    fireEvent.click(button('Other actions'));
    armed(() => fireEvent.click(button('End the task')));
    fireEvent.click(button('Yes, end the task'));
    await waitFor(() => expect(writes(sent)).toHaveLength(1));
    expect(writes(sent)[0]?.body).toEqual({ action: 'cancel', confirmed: true, execution: 'run-b' });
  });

  const picker = async () => {
    await screen.findByText('I am on it.');
    fireEvent.click(button('Other actions'));
    fireEvent.click(button('Start again'));
    return screen.findByRole('button', { name: /Build and review/ });
  };

  it('asks before a start the PC wants confirmed', async () => {
    const confirm = { title: 'This costs a lot', text: 'Five agents.', button: 'Yes, start' };
    const runners = [{ ...sample.newTaskChoices.projects[0]!.runners[0]!, confirm }];
    const { sent } = open('#/tasks/t1/thread', { 'GET /api/tasks/t1/runners': runners });
    const runner = await picker();
    armed(() => fireEvent.click(runner));
    expect(writes(sent)).toEqual([]);
    fireEvent.click(within(screen.getByRole('dialog', { name: 'This costs a lot' })).getByRole('button', { name: 'Yes, start' }));
    await waitFor(() => expect(writes(sent)).toHaveLength(1));
    expect(writes(sent)[0]?.body).toMatchObject({ confirmed: true });
  });

  it('gives each start that went through a key of its own', async () => {
    const { sent } = open('#/tasks/t1/thread');
    fireEvent.click(await picker());
    await waitFor(() => expect(writes(sent)).toHaveLength(1));
    await read();
    fireEvent.click(await picker());
    await waitFor(() => expect(writes(sent)).toHaveLength(2));
    const [first, second] = writes(sent).map((call) => (call.body as { key: string }).key);
    expect(second).not.toBe(first);
  });

  it('offers the runners read for the task itself', async () => {
    const { sent } = open('#/tasks/t1/thread');
    await picker();
    expect(sent.map((call) => call.path)).not.toContain('/api/new-task');
  });
});

describe('a creation whose answer never came', () => {
  it('is asked again as it was', async () => {
    let tries = 0;
    const { sent } = open('#/new', { 'POST /api/tasks': () => (++tries === 1 ? 'offline' : { id: 't9', warning: null }) });
    await screen.findByRole('combobox', { name: 'Project' });
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Add a footer' } });
    fireEvent.click(button('Create and start'));
    await screen.findByRole('button', { name: 'Try again' });
    expect(screen.queryByRole('button', { name: 'Create' })).toBeNull();
    expect(screen.getByRole<HTMLSelectElement>('combobox', { name: 'Project' }).disabled).toBe(true);
    connection.set({ online: true, lastSeen: 1 });
    await read();
    fireEvent.click(button('Try again'));
    await waitFor(() => expect(location.hash).toBe('#/tasks/t9'));
    const [first, second] = writes(sent);
    expect(second?.body).toEqual(first?.body);
  });

  it('takes a new key when the PC had it with something else', async () => {
    const store = draft('spent');
    edit(store, { text: 'hello' });
    const keys: string[] = [];
    const { ApiError } = await import('../api/http');
    const post = async (key: string) => {
      keys.push(key);
      throw new ApiError(409, { code: 'key_reused', message: '', answered: null });
    };
    await submit(store, post, () => 'no');
    await submit(store, post, () => 'no');
    expect(keys[1]).not.toBe(keys[0]);
  });
});

describe('a chat whose first message was refused', () => {
  it('opens with the words kept and the reason', async () => {
    open('#/chats/new', { 'POST /api/chats': { id: 'c1', warning: 'The agent is not installed.' } });
    await screen.findByRole('combobox');
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Why is it slow?' } });
    fireEvent.click(button('Start the chat'));
    await waitFor(() => expect(location.hash).toBe('#/chats/c1'));
    expect(draft('chat:c1').get()).toMatchObject({ text: 'Why is it slow?', error: 'The agent is not installed.' });
  });
});

describe('pictures', () => {
  it('holds the send while one is being prepared, and says when one failed', async () => {
    const store = draft('photos');
    edit(store, { text: 'see' });
    let fail!: (why: Error) => void;
    const adding = addPictures(store, [new Promise((_, reject) => (fail = reject))], 'No picture');
    const post = vi.fn(async () => {});
    await submit(store, post, () => 'no');
    expect(post).not.toHaveBeenCalled();
    fail(new Error('bad'));
    await adding;
    expect(store.get()).toMatchObject({ pending: 0, pictureError: 'No picture', text: 'see' });
  });
});

describe('reading', () => {
  it('reads once more after the read under way, however often it is asked', async () => {
    const waiting: ((value: number) => void)[] = [];
    const load = vi.fn(() => new Promise<number>((done) => waiting.push(done)));
    let seen: { data: number | undefined; fresh: boolean } = { data: undefined, fresh: false };
    function Reader() {
      seen = useResource('counted', load);
      return null;
    }
    draw(<Reader />);
    act(() => {
      refresh();
      refresh();
      refresh();
    });
    expect(load).toHaveBeenCalledTimes(1);
    await act(async () => waiting[0]!(1));
    expect(seen).toMatchObject({ data: 1, fresh: true });
    expect(load).toHaveBeenCalledTimes(2);
    await act(async () => waiting[1]!(2));
    expect(load).toHaveBeenCalledTimes(2);
  });

  it('reads again as soon as the first socket is open', () => {
    const socket: SocketLike = { onopen: null, onmessage: null, onclose: null, send: vi.fn(), close: vi.fn() };
    const changed = vi.fn();
    const live = new Live(() => socket, { changed, views: () => [], patched: () => '', stale: vi.fn(), revoked: vi.fn(), down: vi.fn() });
    live.start();
    socket.onopen?.();
    expect(changed).toHaveBeenCalledOnce();
    live.stop();
  });
});

describe('the first start', () => {
  it('words what the page holds itself like the catalogs do', () => {
    for (const lang of ['en', 'fr'] as const) {
      expect(BOOTSTRAP[lang]).toEqual({ offline: strings[lang]['offline.title'], retry: strings[lang]['common.retry'] });
    }
  });
});
