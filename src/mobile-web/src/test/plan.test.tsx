// A start for later: from the menu of a task to its page.

import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { beforeEach, expect, it } from 'vitest';
import type { PlanView } from '../api/types/PlanView';
import { screenFor } from '../app';
import { useRoute } from '../state/router';
import { tell } from '../state/told';
import { draw, gateway } from './gateway';
import * as sample from './samples';

const plan: PlanView = {
  title: 'Export the table',
  planned: null,
  planned_at: null,
  waits_for: [{ id: 't5', title: 'Fix the login', project: 'docs' }],
  others: [{ id: 't6', title: 'Sort the list', project: null }],
};
const runner = { id: 'agent:dev', name: 'dev', description: 'Claude', confirm: null, revision: 'r1' };

function Page() {
  return screenFor(useRoute());
}

function open(view: PlanView = plan) {
  const sent = gateway({
    'GET /api/tasks/t1': sample.task,
    'GET /api/tasks/t1/plan': view,
    'GET /api/tasks/t1/runners': [runner],
  });
  location.hash = '#/tasks/t1/plan';
  draw(<Page />);
  return () => sent.filter((call) => call.method === 'POST' && !call.path.endsWith('/opened')).map((call) => [call.path, call.body]);
}

beforeEach(() => act(() => tell(null)));

it('plans a start at the time of the phone', async () => {
  const posted = open();
  fireEvent.change(await screen.findByLabelText('When'), { target: { value: '2099-12-02T09:00' } });
  await waitFor(() => expect(screen.getByRole('button', { name: 'Plan' })).toHaveProperty('disabled', false));
  fireEvent.click(screen.getByRole('button', { name: 'Plan' }));
  await screen.findByText('It is planned');
  const at = new Date('2099-12-02T09:00').toISOString();
  expect(posted()).toEqual([['/api/tasks/t1/plan', { at, runner: 'agent:dev', revision: 'r1', project: sample.task.project_id, confirmed: false }]]);
  expect(location.hash).toBe('#/tasks/t1');
});

it('says what is planned, and cancels it', async () => {
  const posted = open({ ...plan, planned: 'Planned start: tomorrow 9:00', planned_at: '2099-12-02T08:00:00Z' });
  await screen.findByText('Planned start: tomorrow 9:00');
  screen.getByRole('button', { name: 'Change the planned start' });
  fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
  await screen.findByText('The planned start is cancelled');
  expect(posted().map(([path]) => path)).toEqual(['/api/tasks/t1/unplan']);
});

it('waits for another task, or no longer', async () => {
  const posted = open();
  fireEvent.change(await screen.findByLabelText('Choose a task…'), { target: { value: 't6' } });
  await waitFor(() => expect(posted()).toEqual([['/api/tasks/t1/waits', { on: 't6', wait: true }]]));
  const stop = await screen.findByRole('button', { name: 'Stop waiting for “Fix the login”' });
  await waitFor(() => expect(stop).toHaveProperty('disabled', false));
  fireEvent.click(stop);
  await waitFor(() => expect(posted()).toHaveLength(2));
  expect(posted()[1]).toEqual(['/api/tasks/t1/waits', { on: 't5', wait: false }]);
});
