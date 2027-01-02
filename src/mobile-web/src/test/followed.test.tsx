// A view the PC keeps up to date by itself: what it sends is shown without asking anything.

import { act, screen } from '@testing-library/react';
import { beforeEach, expect, it, vi } from 'vitest';
import { get } from '../api/http';
import { changed, forgetData, named, patched, stale, useResource } from '../state/resource';
import { draw, gateway } from './gateway';

const PATH = '/api/chats/c1?lang=en';

function Words() {
  const { data } = useResource('chat:c1', () => get<{ text: string }>('/api/chats/c1'));
  return <p>{data?.text ?? '…'}</p>;
}

/** The PC, with what it holds now. */
function pc() {
  const now = { text: 'One.', tag: '"1"' };
  const sent = gateway({ 'GET /api/chats/c1': () => new Response(JSON.stringify({ text: now.text }), { headers: { ETag: now.tag } }) });
  return { now, sent };
}

const settled = (call: () => void = () => {}) => act(async () => {
  call();
  await new Promise((done) => setTimeout(done, 0));
});

beforeEach(forgetData);

it('shows what the PC sends without asking for it', async () => {
  const { sent } = pc();
  draw(<Words />);
  await settled();
  expect(named()).toEqual([{ path: PATH, tag: '"1"' }]);
  let held = '';
  await settled(() => {
    held = patched(PATH, '"1"', '"2"', { o: { text: { s: [4, 0, ' Two.'] } } });
  });
  expect(held).toBe('"2"');
  expect(screen.getByText('One. Two.')).toBeTruthy();
  // "Something changed" is not about a view that is kept up to date.
  await settled(changed);
  expect(sent).toHaveLength(1);
  expect(named()).toEqual([{ path: PATH, tag: '"2"' }]);
});

it('keeps what it holds when the change was made for another version', async () => {
  const { sent } = pc();
  draw(<Words />);
  await settled();
  let held = '';
  await settled(() => {
    held = patched(PATH, '"0"', '"2"', { o: { text: { s: [4, 0, ' Two.'] } } });
  });
  expect(held).toBe('"1"');
  expect(screen.getByText('One.')).toBeTruthy();
  expect(sent).toHaveLength(1);
});

it('reads again what it is told to, or what does not fit what it holds', async () => {
  const quiet = vi.spyOn(console, 'error').mockImplementation(() => {});
  const { now, sent } = pc();
  draw(<Words />);
  await settled();
  Object.assign(now, { text: 'Much longer.', tag: '"9"' });
  await settled(() => stale(PATH));
  expect(screen.getByText('Much longer.')).toBeTruthy();
  expect(sent).toHaveLength(2);
  let held = 'x';
  await settled(() => {
    held = patched(PATH, '"9"', '"10"', { o: { nothing: { s: [0, 0, 'x'] } } });
  });
  // The PC is told that nothing is held: it answers that the view has to be read.
  expect(held).toBe('');
  expect(screen.getByText('Much longer.')).toBeTruthy();
  quiet.mockRestore();
});
