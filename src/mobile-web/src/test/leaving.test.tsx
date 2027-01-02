// A message on its way: in the conversation from the tap on, once, whatever the network does.

import { act, fireEvent, screen } from '@testing-library/react';
import { expect, it } from 'vitest';
import { screenFor } from '../app';
import { refresh } from '../state/resource';
import { parseRoute } from '../state/router';
import { draw, gateway } from './gateway';
import * as sample from './samples';

const turn = (call: () => void = () => {}) => act(async () => {
  call();
  await new Promise((done) => setTimeout(done, 0));
});

/** A chat whose PC answers a message when the test says so. */
async function sendSlowly() {
  let answer: (response: Response) => void = () => {};
  let chat = sample.chat;
  gateway({
    'GET /api/chats/c1': () => chat,
    'POST /api/chats/c1/messages': () => new Promise<Response>((done) => (answer = done)),
  });
  location.hash = '#/chats/c1';
  draw(screenFor(parseRoute('#/chats/c1')));
  const field = await screen.findByRole<HTMLTextAreaElement>('textbox');
  fireEvent.change(field, { target: { value: 'Try the other way' } });
  await turn(() => fireEvent.submit(field.form!));
  const shows = () => turn(() => {
    const mine = { type: 'mine' as const, id: 'new', text: 'Try the other way', stamp: 'now', images: [], waiting: false, unread: null };
    chat = { ...chat, thread: { ...chat.thread, blocks: [...chat.thread.blocks, mine] } };
    refresh();
  });
  return { field, shows, answer: (response: Response) => turn(() => answer(response)) };
}

const said = () => screen.queryAllByText('Try the other way').length;

it('is in the conversation at once, and there once when the PC shows it first', async () => {
  const { field, shows, answer } = await sendSlowly();
  expect(said()).toBe(1);
  expect(field.value).toBe('');
  await shows();
  expect(said()).toBe(1);
  await answer(new Response(null, { status: 204 }));
  expect(said()).toBe(1);
});

it('stays there between the answer of the PC and the conversation that holds it', async () => {
  const { shows, answer } = await sendSlowly();
  await answer(new Response(null, { status: 204 }));
  expect(said()).toBe(1);
  await shows();
  expect(said()).toBe(1);
});

it('comes back to the box when the PC refuses it', async () => {
  const { field, answer } = await sendSlowly();
  await answer(Response.json({ error: { code: 'x', message: 'No', answered: null } }, { status: 409 }));
  expect(field.value).toBe('Try the other way');
  // Only in the box.
  expect(document.querySelector('.thread')?.textContent).not.toContain('Try the other way');
});
