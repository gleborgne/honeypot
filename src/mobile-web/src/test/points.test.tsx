// The logic of the pages of the points: what "Undo" sends or holds back, what a ticked box takes
// along, and the photos of a note when the send fails.

import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { PointPageView } from '../api/types/PointPageView';
import type { PointRowView } from '../api/types/PointRowView';
import type { PointsView } from '../api/types/PointsView';
import { screenFor } from '../app';
import { UNDO_MS } from '../screens/since';
import { forgetPointWords } from '../state/points-done';
import { refresh } from '../state/resource';
import { parseRoute } from '../state/router';
import { draw, gateway, type Route } from './gateway';

const LIST = '/api/tasks/t1/points';
const pictureWords = { photo: 'Photo', other: 'Another photo', remove: 'Remove' };

function row(id: number, over: Partial<PointRowView> = {}): PointRowView {
  return { key: { kind: 'shared', id }, number: id, mark: 'available', state: 'Available', title: `Point ${id}`, place: null, line: null, side: null, leaves: null, cancel: null, tick: `Send point ${id}`, ...over };
}

function list(rows: PointRowView[]): PointsView {
  return {
    title: 'Points',
    task: 'Menu',
    count: null,
    add: 'New point',
    note: { title: 'New point', placeholder: 'What to do', share: 'Share with the task', keep: 'Keep for me', foot_share: 'No agent starts.', foot_keep: 'Only you.', save: 'Save', close: 'Close', send: null, pictures: pictureWords },
    groups: [{ mark: 'available', title: 'Available', count: rows.length, why: '', rows }],
    closed: null,
    empty: null,
  };
}

const page: PointPageView = {
  key: { kind: 'private', id: 'p1' },
  name: 'For me',
  title: 'Mine',
  task: 'Menu',
  mark: 'private',
  state: 'For me',
  asked: 'For me',
  asked_at: 'now',
  text: 'Mine',
  pictures: [],
  place: null,
  rounds: [],
  ended: null,
  moved_to: null,
  leaves: null,
  main: [],
  menu: [{ kind: 'delete', label: 'Delete', hint: null }],
  menu_label: 'More',
  redo: null,
  edit: null,
  delete_held: { text: 'Deleted', undo: 'Undo', undone: 'Kept' },
};

function open(hash: string, routes: Record<string, Route>) {
  forgetPointWords();
  const sent = gateway(routes);
  location.hash = hash;
  draw(screenFor(parseRoute(hash)));
  return sent;
}

const settle = () => act(async () => new Promise((done) => setTimeout(done, 0)));
const tap = (name: string) => fireEvent.click(screen.getByRole('button', { name }));

describe('ticked points', () => {
  it('shows the existing send action for a newly saved point with a recipient', async () => {
    let rows: PointRowView[] = [];
    const sent = open('#/tasks/t1/points', {
      [`GET ${LIST}`]: () => list(rows),
      [`POST ${LIST}`]: () => {
        rows = [row(3)];
        return { text: 'Noted', undo: null, select: 3 };
      },
      [`POST ${LIST}/band`]: { band: { ids: [3], detail: 'Dev is working', button: 'Send to Dev', way: { kind: 'next' }, other: 'Other', choices: [], to_task: null } },
    });
    fireEvent.click(await screen.findByRole('button', { name: 'New point' }));
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Adjust the menu' } });
    tap('Save');
    await screen.findByRole('button', { name: 'Send to Dev' });
    expect(screen.getByRole<HTMLInputElement>('checkbox', { name: 'Send point 3' }).checked).toBe(true);
    expect(sent.find((call) => call.path === `${LIST}/band`)?.body).toEqual({ ids: [3] });
  });

  it('the band asks for what is ticked, and no longer for a point that lost its box', async () => {
    let rows = [row(1), row(2)];
    const band = { ids: [1, 2], detail: 'Two points', button: 'Send 2 points', way: { kind: 'next' }, other: 'Other', choices: [], to_task: null };
    const sent = open('#/tasks/t1/points', {
      [`GET ${LIST}`]: () => list(rows),
      [`POST ${LIST}/band`]: (body: { ids: number[] }) => ({ band: body.ids.length === 2 ? band : { ...band, ids: body.ids, button: `Send point ${body.ids[0]}` } }),
    });
    // Ticked last first: the ids are asked in order.
    fireEvent.click(await screen.findByRole('checkbox', { name: 'Send point 2' }));
    fireEvent.click(screen.getByRole('checkbox', { name: 'Send point 1' }));
    await screen.findByRole('button', { name: 'Send 2 points' });
    rows = [row(1, { tick: null }), row(2)];
    await act(async () => refresh());
    await screen.findByRole('button', { name: 'Send point 2' });
    const asked = sent.filter((call) => call.path === `${LIST}/band`).map((call) => call.body);
    expect(asked.slice(0, 2)).toEqual([{ ids: [2] }, { ids: [1, 2] }]);
    expect(asked.at(-1)).toEqual({ ids: [2] });
  });

  it('says why the words of the band cannot be read, and asks again', async () => {
    let fails = true;
    const band = { ids: [1], detail: 'One point', button: 'Send point 1', way: { kind: 'next' }, other: 'Other', choices: [], to_task: null };
    open('#/tasks/t1/points', {
      [`GET ${LIST}`]: list([row(1)]),
      [`POST ${LIST}/band`]: () => (fails ? [409, { error: { code: 'pc', message: 'These points cannot leave.', answered: null } }] : { band }),
    });
    fireEvent.click(await screen.findByRole('checkbox', { name: 'Send point 1' }));
    await screen.findByText('These points cannot leave.');
    fails = false;
    tap('Try again');
    await screen.findByRole('button', { name: 'Send point 1' });
    expect(screen.queryByText('These points cannot leave.')).toBeNull();
  });

  it('reads the words of the band like a page: no news of them does not read the list again and again', async () => {
    const sent = open('#/tasks/t1/points', { [`GET ${LIST}`]: list([row(1)]), [`POST ${LIST}/band`]: 'offline' });
    fireEvent.click(await screen.findByRole('checkbox', { name: 'Send point 1' }));
    await waitFor(() => expect(sent.some((call) => call.path === `${LIST}/band`)).toBe(true));
    await act(async () => new Promise((end) => setTimeout(end, 200)));
    const of = (method: string, path: string) => sent.filter((call) => call.method === method && call.path === path).length;
    expect(of('POST', `${LIST}/band`)).toBeLessThanOrEqual(6);
    expect(of('GET', LIST)).toBe(1);
  });

  it('forgets the band of a selection that is over', async () => {
    let of = 'first';
    const band = (ids: number[]) => ({ ids, detail: `${of} words`, button: 'Send', way: { kind: 'next' }, other: 'Other', choices: [], to_task: null });
    open('#/tasks/t1/points', { [`GET ${LIST}`]: list([row(1), row(2)]), [`POST ${LIST}/band`]: (body: { ids: number[] }) => ({ band: band(body.ids) }) });
    fireEvent.click(await screen.findByRole('checkbox', { name: 'Send point 1' }));
    await screen.findByText('first words');
    of = 'second';
    fireEvent.click(screen.getByRole('checkbox', { name: 'Send point 2' }));
    await screen.findByText('second words');
    fireEvent.click(screen.getByRole('checkbox', { name: 'Send point 2' }));
    // Not read again yet: the words of the last band, never those kept from before.
    expect(screen.queryByText('first words')).toBeNull();
  });
});

describe('what was just done', () => {
  it('"Undo" sends back the call the PC gave', async () => {
    const call = { kind: 'delete', id: 7 };
    const sent = open('#/tasks/t1/points', {
      [`GET ${LIST}`]: list([]),
      [`POST ${LIST}`]: { text: 'Point 7 noted', undo: { label: 'Undo', undone: 'Removed', call } },
    });
    fireEvent.click(await screen.findByRole('button', { name: 'New point' }));
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'A thing' } });
    tap('Save');
    fireEvent.click(await screen.findByRole('button', { name: 'Undo' }));
    await screen.findByText('Removed');
    expect(sent.find((one) => one.path === `${LIST}/undo`)?.body).toEqual(call);
  });

  it('a private point is deleted only once "Undo" is gone', async () => {
    const path = '/api/tasks/t1/private-points/p1';
    const sent = open('#/tasks/t1/points/private/p1', { [`GET ${path}`]: page, [`GET ${LIST}`]: list([]) });
    const remove = async () => {
      fireEvent.click(await screen.findByRole('button', { name: 'More' }));
      vi.useFakeTimers();
      fireEvent.click(screen.getByRole('button', { name: 'Delete' }));
    };
    const deleted = () => sent.filter((one) => one.path === `${path}/delete`).length;

    await remove();
    // The list says it, with its "Undo".
    location.hash = '#/tasks/t1/points';
    await act(async () => vi.advanceTimersByTimeAsync(UNDO_MS - 1));
    expect(deleted()).toBe(0);
    await act(async () => vi.advanceTimersByTimeAsync(1));
    expect(deleted()).toBe(1);
  });

  it('a held deletion that is undone never leaves the phone', async () => {
    const path = '/api/tasks/t1/private-points/p1';
    const sent = open('#/tasks/t1/points/private/p1', { [`GET ${path}`]: page });
    fireEvent.click(await screen.findByRole('button', { name: 'More' }));
    vi.useFakeTimers();
    fireEvent.click(screen.getByRole('button', { name: 'Delete' }));
    fireEvent.click(screen.getByRole('button', { name: 'Undo' }));
    await act(async () => vi.advanceTimersByTimeAsync(2 * UNDO_MS));
    expect(sent.filter((one) => one.method === 'POST')).toEqual([]);
  });
});

describe('the photos of a new point', () => {
  const photo = () => new File([new Uint8Array([137, 80, 78, 71])], 'shot.png', { type: 'image/png' });

  it('a failed send keeps the words and the photo, and tries again with the same key', async () => {
    let fails = true;
    const sent = open('#/tasks/t1/points', {
      [`GET ${LIST}`]: list([]),
      [`POST ${LIST}`]: () => (fails ? 'offline' : { text: 'Noted', undo: null }),
    });
    fireEvent.click(await screen.findByRole('button', { name: 'New point' }));
    fireEvent.change(document.querySelector('input[type="file"]')!, { target: { files: [photo()] } });
    await screen.findByRole('button', { name: 'Remove shot.png' });
    screen.getByText('Another photo');
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Look' } });
    tap('Save');
    await waitFor(() => expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Save' }).disabled).toBe(false));
    await settle();
    expect(screen.getByRole<HTMLTextAreaElement>('textbox').value).toBe('Look');
    screen.getByRole('button', { name: 'Remove shot.png' });
    fails = false;
    tap('Save');
    await screen.findByText('Noted');
    const writes = sent.filter((one) => one.method === 'POST' && one.path === LIST);
    const bodies = writes.map((one) => one.body as { key: string; images: { media_type: string }[] });
    expect(new Set(bodies.map((body) => body.key)).size).toBe(1);
    expect(bodies.at(-1)?.images.map((image) => image.media_type)).toEqual(['image/png']);
  });

  it('a photo can be taken off, and another kind of file is refused', async () => {
    open('#/tasks/t1/points', { [`GET ${LIST}`]: list([]) });
    fireEvent.click(await screen.findByRole('button', { name: 'New point' }));
    const input = () => document.querySelector('input[type="file"]')!;
    fireEvent.change(input(), { target: { files: [photo()] } });
    fireEvent.click(await screen.findByRole('button', { name: 'Remove shot.png' }));
    expect(screen.queryByRole('button', { name: 'Remove shot.png' })).toBeNull();
    screen.getByText('Photo');
    fireEvent.change(input(), { target: { files: [new File(['%PDF'], 'a.pdf', { type: 'application/pdf' })] } });
    await screen.findByRole('alert');
    expect(screen.queryByRole('button', { name: /^Remove/ })).toBeNull();
  });
});
