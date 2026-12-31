// The card of a batch, corrected or written again.

import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { NoteDraftView } from '../api/types/NoteDraftView';
import { Logbook } from '../screens/logbook';
import { ARM_MS } from '../ui/sheet';
import { draw, gateway, type Route } from './gateway';
import * as sample from './samples';

const CARD = '/api/tasks/t1/logbook/run-2';
const drafted: NoteDraftView = {
  done: { label: 'Done', text: 'The menu answers the keyboard.' },
  left: { label: 'Left', text: '' },
  now: { label: 'Now', text: 'It is read again.' },
  decide: { label: 'To decide', questions: [{ text: 'Keep Alt + M?', why: 'Question of Dev: its text does not change' }] },
  save: 'Save',
};

function open(over: Record<string, Route> = {}) {
  const sent = gateway({ [`GET ${CARD}`]: drafted, [`POST ${CARD}`]: null, [`POST ${CARD}/redo`]: null, ...over });
  draw(<Logbook log={sample.logbook} task="t1" />);
  return () => sent.filter((call) => call.method === 'POST' && call.path.startsWith(CARD));
}
const button = (name: string) => screen.getAllByRole<HTMLButtonElement>('button', { name })[0]!;
const sheet = () => within(screen.getByRole('dialog'));

describe('the card of a batch', () => {
  it('is corrected line by line, its questions being only read', async () => {
    const posts = open();
    fireEvent.click(button('Correct this card'));
    const done = await screen.findByRole('textbox', { name: 'Done' });
    sheet().getByText('Question of Dev: its text does not change');
    expect(sheet().getAllByRole('textbox')).toHaveLength(3);
    fireEvent.change(done, { target: { value: 'One\nTwo' } });
    fireEvent.click(sheet().getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(posts()).toMatchObject([{ path: CARD, body: { done: 'One\nTwo', left: '', now: 'It is read again.' } }]);
  });

  it('stays open with what was typed when the PC refuses it', async () => {
    open({ [`POST ${CARD}`]: [400, { error: { code: 'bad_note', message: 'Now: only one line here.', answered: null } }] });
    fireEvent.click(button('Correct this card'));
    const done = await screen.findByRole<HTMLTextAreaElement>('textbox', { name: 'Done' });
    fireEvent.change(done, { target: { value: 'Mine' } });
    fireEvent.click(sheet().getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(sheet().getByRole<HTMLButtonElement>('button', { name: 'Save' }).disabled).toBe(false));
    expect(done.value).toBe('Mine');
  });

  it('asks before the concierge erases a correction', async () => {
    const posts = open();
    fireEvent.click(button('Write this card again'));
    fireEvent.click(await screen.findByRole('button', { name: 'Keep mine' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(posts()).toEqual([]);
    fireEvent.click(button('Write this card again'));
    const yes = await screen.findByRole('button', { name: 'Write it again' });
    await new Promise((resolve) => setTimeout(resolve, ARM_MS + 50));
    fireEvent.click(yes);
    await waitFor(() => expect(posts()).toMatchObject([{ path: `${CARD}/redo`, body: { erase: true } }]));
  });
});
