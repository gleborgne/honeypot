// A new task made from a ticket.

import { fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import type { TicketImportBody } from '../api/types/TicketImportBody';
import type { TicketSearchBody } from '../api/types/TicketSearchBody';
import { screenFor } from '../app';
import { forgetDrafts } from '../state/draft';
import { parseRoute } from '../state/router';
import { draw, gateway, type Route } from './gateway';
import * as sample from './samples';

const LINK = 'https://github.com/acme/shop/issues/12';
const row = { url: LINK, reference: '#12', title: 'Sort the list', detail: 'already has a task' };
const imported = { url: LINK, reference: '#12', text: '# Sort the list', own: '# Sort the list' };

function open(over: Record<string, Route> = {}) {
  const sent = gateway({
    'GET /api/new-task': sample.newTaskChoices,
    'GET /api/tickets': [{ id: 'a1', name: 'github.com/acme/shop' }, { id: 'a2', name: 'dev.azure.com/acme' }],
    'POST /api/tickets/search': { link: null, tickets: [row] },
    'POST /api/tickets/import': imported,
    'POST /api/tasks': { id: 't9', warning: null },
    ...over,
  });
  location.hash = '#/new';
  draw(screenFor(parseRoute('#/new')));
  return <T,>(path: string) => sent.filter((call) => call.method === 'POST' && call.path === path).map((call) => call.body as T);
}
const button = (name: string) => screen.findByRole('button', { name });
const what = () => screen.getByPlaceholderText<HTMLTextAreaElement>(/./);

afterEach(forgetDrafts);

describe('a ticket', () => {
  it('fills the text, and its link goes with the task', async () => {
    const posts = open();
    fireEvent.click(await button('Import a ticket'));
    const line = await screen.findByRole('button', { name: /Sort the list/ });
    expect(line.textContent).toContain('#12 · already has a task');
    expect(posts<TicketSearchBody>('/api/tickets/search')).toEqual([{ account: 'a1', words: '' }]);
    fireEvent.click(line);
    await waitFor(() => expect(what().value).toBe('# Sort the list'));
    expect(screen.getByRole('link', { name: '#12' }).getAttribute('href')).toBe(LINK);
    fireEvent.click(await button('Create'));
    await waitFor(() => expect(posts('/api/tasks')).toMatchObject([{ text: '# Sort the list', ticket: LINK }]));
  });

  it('is unlinked with its text, unless the text was changed', async () => {
    open();
    const take = async () => {
      fireEvent.click(await button('Import a ticket'));
      fireEvent.click(await screen.findByRole('button', { name: /Sort the list/ }));
      return button('Remove the link to the ticket');
    };
    fireEvent.click(await take());
    expect(what().value).toBe('');
    const unlink = await take();
    fireEvent.change(what(), { target: { value: 'Mine now' } });
    fireEvent.click(unlink);
    expect(what().value).toBe('Mine now');
  });

  it('is found by its link, even without an account', async () => {
    const posts = open({ 'GET /api/tickets': [], 'POST /api/tickets/search': { link: LINK, tickets: [] } });
    fireEvent.click(await button('Import a ticket'));
    await screen.findByText(/No account on the PC/);
    fireEvent.change(screen.getByRole('textbox', { name: /Words, a number/ }), { target: { value: LINK } });
    fireEvent.click(await button('Search'));
    await waitFor(() => expect(posts<TicketImportBody>('/api/tickets/import')).toEqual([{ link: LINK, text: '', before: null }]));
  });

  it('says why the site did not answer, and leaves the text alone', async () => {
    open({ 'POST /api/tickets/search': [409, { error: { code: 'ticket_site_failed', message: 'The site did not answer.', answered: null } }] });
    fireEvent.change(what(), { target: { value: 'Mine' } });
    fireEvent.click(await button('Import a ticket'));
    await screen.findByText('The site did not answer.');
    fireEvent.click(await button('Cancel'));
    expect(what().value).toBe('Mine');
  });
});
