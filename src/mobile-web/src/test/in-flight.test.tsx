// What changes while something is on its way: a sheet left open, a pairing made anew, a response
// that never comes. Nothing is then approved unread, done twice or said to be what it is not.

import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { App, screenFor } from '../app';
import { api } from '../api/client';
import { ApiError, deviceKey, setDeviceKey, Unreachable } from '../api/http';
import { connection } from '../state/connection';
import { draft, edit, submit } from '../state/draft';
import { mayHaveAnswered } from '../state/request-memory';
import { refresh } from '../state/resource';
import { parseRoute } from '../state/router';
import { ARM_MS } from '../ui/sheet';
import { draw, gateway, strings, type Route, type Sent } from './gateway';
import * as sample from './samples';

const refusal = (status: number, code: string, message = code) => [status, { error: { code, message, answered: null } }];
const answeredElsewhere = [
  409,
  { error: { code: 'already_answered', message: 'Answered', answered: { sentence: 'Answered at 10:40.' } } },
];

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
const select = (name: string) => screen.getByRole<HTMLSelectElement>('combobox', { name });
const writes = (sent: Sent[]) => sent.filter((call) => call.method === 'POST' && !/\/(opened|present)$/.test(call.path));
const turn = () => new Promise((done) => setTimeout(done, 0));
const read = async (change: () => void = refresh) => {
  await act(async () => {
    change();
    await turn();
  });
};
function armed(tap: () => void) {
  vi.useFakeTimers();
  tap();
  act(() => vi.advanceTimersByTime(ARM_MS));
  vi.useRealTimers();
}
/** A response that arrives when the test says so. */
function later() {
  let settle!: (response: Response) => void;
  const promise = new Promise<Response>((done) => (settle = done));
  return {
    route: () => promise,
    answer: (body: unknown, status = 200) => settle(Response.json(body, { status })),
  };
}
const notPaired = { error: { code: 'not_paired', message: 'Not paired', answered: null } };

describe('changes that were read while they had no revision', () => {
  const held = { ...sample.review, review: { ...sample.review.review!, seen: null } };
  const changedSince = 'The code changed since you looked. Open the changes again to decide.';

  it('are read again before the review can be approved', async () => {
    let view: typeof sample.review = held;
    let diff: typeof sample.diff = { ...sample.diff, seen: null };
    const extra = { 'GET /api/requests/r3': () => view, 'GET /api/requests/r3/diff': () => diff };
    const reading = open('#/requests/r3/diff', extra);
    await screen.findByText('src/price.ts');
    reading.view.unmount();

    view = sample.review;
    diff = sample.diff;
    const back = draw(screenFor(parseRoute('#/requests/r3')));
    await screen.findByText(changedSince);
    expect(button('Approve').disabled).toBe(true);
    back.unmount();

    const again = draw(screenFor(parseRoute('#/requests/r3/diff')));
    await screen.findByText('src/price.ts');
    again.unmount();
    draw(screenFor(parseRoute('#/requests/r3')));
    await screen.findByText('The reviewer approves');
    expect(button('Approve').disabled).toBe(false);
  });
});

describe('a refusal of an old key', () => {
  afterEach(() => setDeviceKey(null));

  it('leaves the key of a pairing made since', async () => {
    const slow = later();
    gateway({ 'GET /api/board': slow.route });
    setDeviceKey('old');
    const reading = api.board().catch((error: unknown) => error);
    setDeviceKey('new');
    slow.answer(notPaired, 401);
    await reading;
    expect(deviceKey()).toBe('new');
  });

  it('from the socket opened with it, makes the page listen with the new one', async () => {
    setDeviceKey('old');
    const sockets: { protocols: string[]; onmessage: ((event: { data: unknown }) => void) | null }[] = [];
    vi.stubGlobal(
      'WebSocket',
      class {
        onmessage: ((event: { data: unknown }) => void) | null = null;
        constructor(
          _url: string,
          readonly protocols: string[],
        ) {
          sockets.push(this);
        }
        close() {}
      },
    );
    gateway({ ...routes, 'GET /api/session': { device_name: 'iPhone', secure: false, version: '0.2.0' } });
    draw(<App />);
    await screen.findByRole('heading', { name: sample.board.title });
    setDeviceKey('new');
    act(() => sockets[0]!.onmessage?.({ data: JSON.stringify({ type: 'revoked' }) }));
    expect(deviceKey()).toBe('new');
    expect(sockets.at(-1)!.protocols).toEqual(['hp', 'key.new']);
    screen.getByRole('heading', { name: sample.board.title });
  });

  it('is not what forgetting the phone removes either', async () => {
    setDeviceKey('old');
    const slow = later();
    open('#/settings', {
      'GET /api/session': { device_name: 'iPhone', secure: false, version: '0.2.0' },
      'POST /api/unpair': slow.route,
    });
    armed(() => fireEvent.click(button('Forget this phone')));
    fireEvent.click(within(screen.getByRole('dialog')).getAllByRole('button')[1]!);
    await read(() => {});
    setDeviceKey('new');
    await read(() => slow.answer({}));
    expect(deviceKey()).toBe('new');
  });
});

describe('a message of which only the pictures arrived', () => {
  const picture = { blob: new Blob(['x']), body: { name: 'a.png', media_type: 'image/png', data: 'eA==' } };

  it('keeps the text alone, to be sent as something new', async () => {
    const store = draft('task:t1');
    edit(store, { text: 'look', images: [picture] });
    const sent: { key: string; images: number }[] = [];
    const post = async (key: string, _text: string, images: unknown[]) => {
      sent.push({ key, images: images.length });
      if (images.length > 0) throw new ApiError(409, { code: 'partly_sent', message: 'half', answered: null });
    };
    await submit(store, post, () => 'half');
    expect(store.get()).toMatchObject({ text: 'look', images: [], key: null });
    await submit(store, post, () => 'half');
    expect(sent[1]).toMatchObject({ images: 0 });
    expect(sent[1]!.key).not.toBe(sent[0]!.key);
  });

  it('says so, and reads the conversation again', async () => {
    const { sent } = open('#/tasks/t1/thread', { 'POST /api/tasks/t1/messages': refusal(409, 'partly_sent', 'Only the pictures arrived.') });
    const box = await screen.findByRole('textbox');
    const reads = () => sent.filter((call) => call.path === '/api/tasks/t1/thread').length;
    const before = reads();
    fireEvent.change(box, { target: { value: 'look' } });
    fireEvent.submit(box.closest('form')!);
    await screen.findByText('Only the pictures arrived.');
    await waitFor(() => expect(reads()).toBeGreaterThan(before));
  });
});

describe('a message whose answer is lost', () => {
  const write = async (answers: Route[]) => {
    let call = 0;
    const { sent } = open('#/tasks/t1/thread', { 'POST /api/tasks/t1/messages': () => answers[call++] });
    const box = await screen.findByRole<HTMLTextAreaElement>('textbox');
    fireEvent.change(box, { target: { value: 'hello' } });
    fireEvent.submit(box.closest('form')!);
    return { box, keys: () => writes(sent).map((one) => (one.body as { key: string }).key) };
  };

  it('is sent again with the same key, without a word', async () => {
    const { box, keys } = await write(['offline', refusal(409, 'not_confirmed', 'Not confirmed.')]);
    await waitFor(() => expect(keys()).toHaveLength(3));
    await waitFor(() => expect(box.value).toBe(''));
    expect(new Set(keys()).size).toBe(1);
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('is said not to have gone after two more tries', async () => {
    const { box, keys } = await write(['offline', 'offline', 'offline']);
    await screen.findByRole('alert');
    expect(keys()).toHaveLength(3);
    expect(box.value).toBe('hello');
  });

  it('keeps its key when the person sends it again, and takes a new one once changed', async () => {
    const unsure = refusal(409, 'not_confirmed', 'Not confirmed.');
    const { box, keys } = await write([unsure, unsure, unsure, unsure, unsure, unsure]);
    fireEvent.click(await screen.findByRole('button', { name: strings.en['common.retry']! }));
    await waitFor(() => expect(keys()).toHaveLength(6));
    expect(new Set(keys()).size).toBe(1);
    await screen.findByRole('alert');
    fireEvent.change(box, { target: { value: 'hello you' } });
    fireEvent.submit(box.closest('form')!);
    await waitFor(() => expect(keys()).toHaveLength(7));
    expect(keys()[6]).not.toBe(keys()[0]);
  });

  it('is not sent again when the PC refuses it', async () => {
    const { keys } = await write([refusal(409, 'nobody_to_write_to', 'Nobody.')]);
    await screen.findByRole('alert');
    expect(keys()).toHaveLength(1);
  });
});

describe('what is promised after no answer', () => {
  it('is nothing that a restart of the PC would break', () => {
    expect(strings.en['write.not_sent_offline']).toMatch(/PC restarted.*check/);
    expect(strings.fr['write.not_sent_offline']).toMatch(/PC a redémarré.*vérifie/);
  });
});

describe('while a creation is on its way', () => {
  it('nothing that says what is created can be changed', async () => {
    open('#/new', { 'POST /api/tasks': () => new Promise(() => {}) });
    await screen.findByRole('combobox', { name: 'Project' });
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Add a footer' } });
    fireEvent.click(button('Create and start'));
    expect(select('Project').disabled).toBe(true);
    expect(screen.getAllByRole<HTMLSelectElement>('combobox').map((box) => box.disabled)).toEqual([true, true]);
  });

  it('nor the project of a new chat', async () => {
    open('#/chats/new', { 'POST /api/chats': () => new Promise(() => {}) });
    await screen.findByRole('combobox');
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Why?' } });
    fireEvent.click(button('Start the chat'));
    expect(screen.getByRole<HTMLSelectElement>('combobox').disabled).toBe(true);
  });

  it('keeps the key that left when the answer is lost', async () => {
    const store = draft('new-task');
    edit(store, { text: 'hello' });
    let left = '';
    await submit(
      store,
      async (key) => {
        left = key;
        edit(store, {});
        throw new Unreachable();
      },
      () => 'no',
    );
    expect(store.get().key).toBe(left);
  });
});

describe('an outcome the PC could not confirm', () => {
  it('is not called "not sent" when the next try is refused', async () => {
    let tries = 0;
    open('#/requests/r2', {
      'POST /api/requests/r2/answer': () => (++tries === 1 ? refusal(409, 'not_confirmed', 'Not confirmed.') : answeredElsewhere),
    });
    fireEvent.click(await screen.findByLabelText('Yearly'));
    fireEvent.click(button('Send the answer'));
    await screen.findByText(strings.en['write.check_board']!);
    await read();
    fireEvent.click(button('Send the answer'));
    await screen.findByText('Answered at 10:40.');
    expect(screen.queryByText('Your answer from here was not sent.')).toBeNull();
  });

  it('is remembered when the answer left from the Board', async () => {
    const card = { ...sample.permissionCard, quick: true };
    const { view } = open('#/', {
      'GET /api/board': { ...sample.board, requests: [card] },
      'POST /api/requests/r1/answer': 'offline',
      'GET /api/requests/r1': sample.permission,
    });
    fireEvent.click(await screen.findByRole('button', { name: 'Allow' }));
    await read(() => {});
    view.unmount();
    expect(mayHaveAnswered('r1')).toBe(true);
  });

  it('spends the key of a creation: to be checked, then asked as something new', async () => {
    let tries = 0;
    const { sent } = open('#/new', {
      'POST /api/tasks': () => (++tries === 1 ? refusal(409, 'not_confirmed', 'Not confirmed.') : { id: 't9', warning: null }),
    });
    await screen.findByRole('combobox', { name: 'Project' });
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Add a footer' } });
    fireEvent.click(button('Create and start'));
    await screen.findByText(strings.en['write.check_board']!);
    expect(screen.queryByRole('button', { name: 'Try again' })).toBeNull();
    expect(select('Project').disabled).toBe(false);
    await read(() => {});
    fireEvent.click(button('Create and start'));
    await waitFor(() => expect(location.hash).toBe('#/tasks/t9'));
    const [first, second] = writes(sent).map((call) => (call.body as { key: string }).key);
    expect(second).not.toBe(first);
  });
});

describe('where a creation goes', () => {
  const flow = sample.newTaskChoices.projects[0]!.runners[0]!;
  const two = { id: 'p3', name: 'shop', runners: [flow, { ...flow, id: 'other', name: 'Other' }] };
  const all = { projects: [sample.newTaskChoices.projects[0]!, two] };
  const notConfirmed = refusal(409, 'not_confirmed', 'Not confirmed.');

  it('is still what was chosen after the person went to check', async () => {
    const extra = { 'GET /api/new-task': all, 'POST /api/tasks': notConfirmed, 'POST /api/chats': notConfirmed };
    const task = open('#/new', extra);
    await screen.findByRole('combobox', { name: 'Project' });
    fireEvent.change(select('Project'), { target: { value: 'p3' } });
    fireEvent.change(screen.getAllByRole('combobox')[1]!, { target: { value: 'other' } });
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Add a footer' } });
    fireEvent.click(button('Create and start'));
    await screen.findByText(strings.en['write.check_board']!);
    task.view.unmount();
    const again = draw(screenFor(parseRoute('#/new')));
    await screen.findByRole('combobox', { name: 'Project' });
    expect(screen.getAllByRole<HTMLSelectElement>('combobox').map((box) => box.value)).toEqual(['p3', 'other']);
    again.unmount();

    const chat = draw(screenFor(parseRoute('#/chats/new')));
    fireEvent.change(await screen.findByRole('combobox'), { target: { value: 'p3' } });
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Why?' } });
    fireEvent.click(button('Start the chat'));
    await screen.findByText(strings.en['write.check_board']!);
    chat.unmount();
    draw(screenFor(parseRoute('#/chats/new')));
    expect((await screen.findByRole<HTMLSelectElement>('combobox')).value).toBe('p3');
  });

  it('is asked again when the project is no longer there', async () => {
    let offered = all;
    open('#/new', { 'GET /api/new-task': () => offered });
    await screen.findByRole('combobox', { name: 'Project' });
    fireEvent.change(select('Project'), { target: { value: 'p3' } });
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Add a footer' } });
    expect(button('Create and start').disabled).toBe(false);
    offered = { projects: [all.projects[0]!] };
    await read();
    await waitFor(() => expect(button('Create and start').disabled).toBe(true));
    expect(select('Project').value).toBe('');
    fireEvent.change(select('Project'), { target: { value: 'p1' } });
    expect(button('Create and start').disabled).toBe(false);
  });
});

describe('a task moved to another project', () => {
  it('closes the list of who does it, and a start names the project on screen', async () => {
    let task = sample.task;
    const { sent } = open('#/tasks/t1/thread', { 'GET /api/tasks/t1': () => task });
    await screen.findByText('I am on it.');
    const list = async () => {
      fireEvent.click(await screen.findByRole('button', { name: 'Other actions' }));
      fireEvent.click(button('Start again'));
      return screen.findByRole('button', { name: /Build and review/ });
    };
    await list();
    task = { ...sample.task, project_id: 'p2' };
    await read();
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    fireEvent.click(await list());
    await waitFor(() => expect(writes(sent)[0]?.body).toMatchObject({ project: 'p2', runner: 'flow' }));
  });
});

describe('a confirmation the PC asks for after the screen was left', () => {
  it('is a no, and the draft is free again', async () => {
    const slow = later();
    const { view } = open('#/new', { 'POST /api/tasks': slow.route });
    await screen.findByRole('combobox', { name: 'Project' });
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Add a footer' } });
    fireEvent.click(button('Create and start'));
    view.unmount();
    await read(() => slow.answer({ error: { code: 'confirmation_required', message: 'Sure?', answered: null } }, 409));
    await waitFor(() => expect(draft('new-task').get().sending).toBe(false));
  });
});

describe('a recipe that changed since it was shown', () => {
  const shown = sample.newTaskChoices.projects[0]!.runners[0]!;
  const choices = (revision: string) => ({
    projects: [{ ...sample.newTaskChoices.projects[0]!, runners: [{ ...shown, revision }] }],
  });
  const changed = refusal(409, 'recipe_changed', 'The recipe changed.');
  const bodies = (sent: Sent[]) => writes(sent).map((call) => call.body as { key: string; revision: string });

  it('is read again before the creation is asked anew', async () => {
    let revision = 'rev-1';
    let tries = 0;
    const { sent } = open('#/new', {
      'GET /api/new-task': () => choices(revision),
      'POST /api/tasks': () => (++tries === 1 ? changed : { id: 't9', warning: null }),
    });
    await screen.findByRole('combobox', { name: 'Project' });
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Add a footer' } });
    revision = 'rev-2';
    fireEvent.click(button('Create and start'));
    await screen.findByText('The recipe changed.');
    await read(() => {});
    fireEvent.click(button('Create and start'));
    await waitFor(() => expect(location.hash).toBe('#/tasks/t9'));
    const [first, second] = bodies(sent);
    expect([first!.revision, second!.revision]).toEqual(['rev-1', 'rev-2']);
    expect(second!.key).not.toBe(first!.key);
  });

  it('is read again before a task is started anew', async () => {
    let revision = 'rev-1';
    const { sent } = open('#/tasks/t1/thread', {
      'GET /api/tasks/t1/runners': () => choices(revision).projects[0]!.runners,
      'POST /api/tasks/t1/start': changed,
    });
    const start = async () => {
      fireEvent.click(await screen.findByRole('button', { name: 'Other actions' }));
      fireEvent.click(button('Start again'));
      fireEvent.click(await screen.findByRole('button', { name: /Build and review/ }));
    };
    await screen.findByText('I am on it.');
    await start();
    await screen.findByText('The recipe changed.');
    revision = 'rev-2';
    await read();
    fireEvent.click(button('Other actions'));
    fireEvent.click(button('Start again'));
    await read();
    fireEvent.click(button(/Build and review/));
    await waitFor(() => expect(writes(sent)).toHaveLength(2));
    const [first, second] = bodies(sent);
    expect([first!.revision, second!.revision]).toEqual(['rev-1', 'rev-2']);
    expect(second!.key).not.toBe(first!.key);
  });
});

describe('another pairing since the answer was lost', () => {
  afterEach(() => setDeviceKey(null));
  const check = strings.en['write.check_board']!;

  it('sends nothing by itself, and asks for the confirmation again', async () => {
    setDeviceKey('old');
    const confirm = { title: 'Runs a command', text: 'On your PC.', button: 'Yes, start' };
    const runner = { ...sample.newTaskChoices.projects[0]!.runners[0]!, confirm };
    let tries = 0;
    const { sent } = open('#/new', {
      'GET /api/new-task': { projects: [{ ...sample.newTaskChoices.projects[0]!, runners: [runner] }] },
      'POST /api/tasks': () => (++tries === 1 ? 'offline' : { id: 't9', warning: null }),
    });
    await screen.findByRole('combobox', { name: 'Project' });
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Add a footer' } });
    const confirmed = async () => {
      armed(() => fireEvent.click(button('Create and start')));
      await read(() => fireEvent.click(button('Yes, start')));
    };
    await confirmed();
    await screen.findByRole('button', { name: 'Try again' });
    setDeviceKey('new');
    await read(() => connection.set({ online: true, lastSeen: 1 }));
    await read(() => fireEvent.click(button('Try again')));
    await screen.findByText(check);
    expect(writes(sent)).toHaveLength(1);
    expect(screen.getByRole<HTMLTextAreaElement>('textbox').value).toBe('Add a footer');
    await confirmed();
    await waitFor(() => expect(writes(sent)).toHaveLength(2));
    const [first, second] = writes(sent).map((call) => (call.body as { key: string }).key);
    expect(second).not.toBe(first);
  });

  it('holds the start of a task until it was said', async () => {
    setDeviceKey('old');
    const { sent } = open('#/tasks/t1/thread', { 'POST /api/tasks/t1/start': 'offline' });
    const start = async () => {
      fireEvent.click(await screen.findByRole('button', { name: 'Other actions' }));
      fireEvent.click(button('Start again'));
      fireEvent.click(await screen.findByRole('button', { name: /Build and review/ }));
    };
    await screen.findByText('I am on it.');
    await start();
    await waitFor(() => expect(writes(sent)).toHaveLength(1));
    setDeviceKey('new');
    await read(() => connection.set({ online: true, lastSeen: 1 }));
    await read();
    await start();
    await screen.findByText(check);
    expect(writes(sent)).toHaveLength(1);
  });
});

describe('a permission only the PC can give', () => {
  it('is not offered in a chat, and says why', async () => {
    const chat = {
      ...sample.chat,
      thread: {
        ...sample.chat.thread,
        blocks: sample.chat.thread.blocks.map((block) =>
          block.type === 'ask' ? { ...block, choices: [sample.choice('allow', 'Allow', { blocked: 'Only on the PC.' })] } : block,
        ),
      },
    };
    open('#/chats/c1', { 'GET /api/chats/c1': chat });
    await screen.findByText('Only on the PC.');
    expect(button('Allow').disabled).toBe(true);
  });
});

describe('a sheet left open', () => {
  it('closes when the request of the chat is gone', async () => {
    let chat = {
      ...sample.chat,
      thread: {
        ...sample.chat.thread,
        blocks: sample.chat.thread.blocks.map((block) =>
          block.type === 'ask'
            ? { ...block, choices: [sample.choice('allow', 'Allow', { confirm: { title: 'Sure?', text: 'No way back.', button: 'Yes' } })] }
            : block,
        ),
      },
    };
    const { sent } = open('#/chats/c1', { 'GET /api/chats/c1': () => chat });
    fireEvent.click(await screen.findByRole('button', { name: 'Allow' }));
    screen.getByRole('dialog', { name: 'Sure?' });
    chat = { ...chat, thread: { ...chat.thread, blocks: [] } };
    await read();
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(writes(sent)).toEqual([]);
  });

  it('closes when the request was answered elsewhere', async () => {
    let gone = false;
    const { sent } = open('#/requests/r1', { 'GET /api/requests/r1': () => (gone ? answeredElsewhere : sample.permission) });
    fireEvent.click(await screen.findByRole('button', { name: 'Allow' }));
    screen.getByRole('dialog', { name: 'You cannot undo this' });
    gone = true;
    await read(() => connection.set({ online: true, lastSeen: 1 }));
    await read();
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(writes(sent)).toEqual([]);
  });

  it('closes when what saying yes would do has changed', async () => {
    const confirm = { title: 'Runs a command', text: 'On your PC.', button: 'Yes' };
    const choices = [sample.choice('request_changes', 'Ask for changes', { confirm })];
    let view = { ...sample.review, choices };
    const { sent } = open('#/requests/r3', { 'GET /api/requests/r3': () => view });
    fireEvent.click(await screen.findByRole('button', { name: 'Ask for changes' }));
    screen.getByRole('dialog', { name: 'Runs a command' });
    view = {
      ...view,
      hand_edits: { title: '1 file changed by hand', lines: [], notes: [], put_aside: 'Your edits are put aside.' },
    };
    await read();
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    screen.getByText(strings.en['request.consequence_changed']!);
    expect(writes(sent)).toEqual([]);
  });

  it('closes when the task can no longer be cancelled', async () => {
    let task = sample.task;
    open('#/tasks/t1/thread', { 'GET /api/tasks/t1': () => task });
    await screen.findByText('I am on it.');
    fireEvent.click(button('Other actions'));
    fireEvent.click(button('End the task'));
    screen.getByRole('dialog', { name: 'End this task?' });
    task = { ...sample.task, can_cancel: false };
    await read();
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });
});

describe('a start whose answer never came', () => {
  const start = async () => {
    fireEvent.click(await screen.findByRole('button', { name: 'Other actions' }));
    fireEvent.click(button('Start again'));
    fireEvent.click(await screen.findByRole('button', { name: /Build and review/ }));
  };
  const keys = (sent: Sent[]) => writes(sent).map((call) => (call.body as { key: string }).key);

  it('is retried with its key until another run shows up', async () => {
    let task = sample.task;
    const { sent } = open('#/tasks/t1/thread', { 'GET /api/tasks/t1': () => task, 'POST /api/tasks/t1/start': 'offline' });
    await screen.findByText('I am on it.');
    await start();
    await waitFor(() => expect(writes(sent)).toHaveLength(1));
    await read(() => connection.set({ online: true, lastSeen: 1 }));
    await start();
    await waitFor(() => expect(writes(sent)).toHaveLength(2));
    task = { ...sample.task, execution: 'run-b' };
    await read(() => connection.set({ online: true, lastSeen: 2 }));
    await read();
    await start();
    await waitFor(() => expect(writes(sent)).toHaveLength(3));
    const [first, second, third] = keys(sent);
    expect(second).toBe(first);
    expect(third).not.toBe(first);
  });
});
