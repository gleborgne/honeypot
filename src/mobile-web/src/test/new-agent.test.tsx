// One more agent in a task: the button, the form, and where its answer leads.

import { fireEvent, screen, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { screenFor } from '../app';
import { parseRoute } from '../state/router';
import { draw, gateway, type Route } from './gateway';
import { task } from './samples';

const RUNNERS = [
  { id: 'full', name: 'full', description: '3 steps', confirm: null, revision: 'r0' },
  { id: 'agent:dev', name: 'dev', description: 'Claude · sonnet', confirm: null, revision: 'r1' },
  { id: 'agent:analyst', name: 'analyst', description: 'Claude · opus', confirm: null, revision: 'r2' },
];

function open(hash: string, routes: Record<string, Route>) {
  const sent = gateway(routes);
  location.hash = hash;
  draw(screenFor(parseRoute(hash)));
  return sent;
}

describe('one more agent', () => {
  it('is added from the agents of the task, even when none worked yet', async () => {
    open('#/tasks/t1/agents', { 'GET /api/tasks/t1': () => ({ ...task, id: 't1', crew: [], team: null }) });
    const add = await screen.findByRole('link', { name: 'Add an agent' });
    expect(add.getAttribute('href')).toBe('#/tasks/t1/agents/new');
  });

  it('starts with the words and opens its conversation', async () => {
    const sent = open('#/tasks/t1/agents/new', {
      'GET /api/tasks/t1': () => ({ ...task, id: 't1' }),
      'GET /api/tasks/t1/runners': () => RUNNERS,
      'POST /api/tasks/t1/agents': () => ({ place: { execution: 'e2', agent: 'analyst-1' } }),
    });
    const who = await screen.findByRole('combobox', { name: 'Agent' });
    // A recipe is not somebody to talk to.
    expect(screen.queryByRole('option', { name: 'full' })).toBeNull();
    fireEvent.change(who, { target: { value: 'agent:analyst' } });
    const send = screen.getByRole('button', { name: 'Send' });
    expect(send).toHaveProperty('disabled', true);
    fireEvent.change(screen.getByRole('textbox', { name: 'Your message' }), { target: { value: 'Explain the cache' } });
    fireEvent.click(send);
    await waitFor(() => expect(location.hash).toBe('#/tasks/t1/agents/e2/analyst-1'));
    const body = JSON.stringify(sent);
    expect(body).toContain('Explain the cache');
    expect(body).toContain('agent:analyst');
    expect(body).toContain('r2');
  });
});
