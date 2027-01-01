// Where the code of a task stands, and its two ways out: a sheet says what happens, and the PC gets
// the code that was on the screen.

import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { BranchesView } from '../api/types/BranchesView';
import type { WorkLineView } from '../api/types/WorkLineView';
import { Delivery } from '../screens/delivery';
import { gateway, type Route } from './gateway';

const line: WorkLineView = {
  place: 'w1',
  name: null,
  facts: [
    { text: '1 file not committed', settled: false },
    { text: 'Not in main yet', settled: false },
  ],
  merge: { button: 'Merge into main', title: 'Merge into main?', why: 'The work goes into main.', message: 'Menu' },
  propose: { button: 'Make a PR', title: 'Make a PR?', why: 'The branch goes online.', message: 'Menu' },
  pull_request: null,
  seen: 'r1',
};

function open(over: Partial<WorkLineView>, leave: Route) {
  const view: BranchesView = { text: '', lines: [{ ...line, ...over }] };
  const sent = gateway({ 'GET /api/tasks/t1/branches': view, 'POST /api/tasks/t1/leave': leave, 'POST /api/tasks/t1/messages': {} });
  render(<Delivery task="t1" calls fresh />);
  return () => sent.filter((call) => call.method === 'POST');
}

const press = (name: string) => fireEvent.click(screen.getByRole('button', { name }));
const sheet = () => within(screen.getByRole('dialog'));

describe('the code of a task', () => {
  it('leaves after the sheet said what happens, with the code that was read', async () => {
    const posts = open({}, { text: 'The PR is open.', solve: null });
    await screen.findByText('Not in main yet');
    press('Make a PR');
    sheet().getByText('The branch goes online.');
    expect(posts()).toEqual([]);
    fireEvent.change(sheet().getByRole('textbox'), { target: { value: 'The menu' } });
    fireEvent.click(sheet().getByRole('button', { name: 'Make a PR' }));
    await screen.findByText('The PR is open.');
    expect(posts()[0]!.body).toMatchObject({ place: 'w1', way: 'pull_request', message: 'The menu', seen: 'r1' });
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('asks an agent to solve a conflict', async () => {
    const posts = open({}, { text: 'Conflict with main', solve: 'Merge main in this branch.' });
    await screen.findByText('Not in main yet');
    press('Merge into main');
    fireEvent.click(sheet().getByRole('button', { name: 'Merge into main' }));
    await screen.findByText('Conflict with main');
    fireEvent.click(screen.getAllByRole('button')[0]!);
    await waitFor(() => expect(posts()).toHaveLength(2));
    expect(posts()[1]!.body).toMatchObject({ text: 'Merge main in this branch.' });
  });

  it('opens the pull request that is there', async () => {
    open({ merge: null, propose: null, pull_request: 'https://github.com/a/b/pull/1' }, {});
    await screen.findByText('Not in main yet');
    expect(screen.getByRole('link').getAttribute('href')).toBe('https://github.com/a/b/pull/1');
    expect(screen.queryByRole('button')).toBeNull();
  });
});
