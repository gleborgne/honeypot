// The next form starts from the project and the agent chosen last.

import { cleanup, fireEvent, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { NewTaskChoices } from '../api/types/NewTaskChoices';
import { screenFor } from '../app';
import { forgetDrafts } from '../state/draft';
import { chooseProject } from '../state/project';
import { useRoute } from '../state/router';
import { draw, gateway } from './gateway';
import * as sample from './samples';

const runner = (id: string) => ({ id, name: id, description: '', confirm: null, revision: `rev-${id}` });
const project = (id: string, runners: string[]) => ({ id, name: id, runners: runners.map(runner), agent_review: null });
const choices: NewTaskChoices = { projects: [project('p1', ['flow', 'dev']), project('p2', ['flow', 'dev'])] };

function Page() {
  return screenFor(useRoute());
}

function open(hash: string, offered = choices) {
  cleanup();
  // As after the page was closed: only what the phone keeps is left.
  forgetDrafts();
  gateway({ 'GET /api/new-task': offered, 'GET /api/board': sample.board });
  location.hash = hash;
  draw(<Page />);
}

const field = async (name: string) => (await screen.findByRole('combobox', { name })) as HTMLSelectElement;
const choose = async (name: string, value: string) => fireEvent.change(await field(name), { target: { value } });

beforeEach(() => chooseProject(null));

describe('the last choice', () => {
  it('is the project and the agent of the next task, each project with its own agent', async () => {
    open('#/new');
    await choose('Project', 'p2');
    await choose('Who takes it', 'dev');
    open('#/new');
    expect((await field('Project')).value).toBe('p2');
    expect((await field('Who takes it')).value).toBe('dev');
    await choose('Project', 'p1');
    expect((await field('Who takes it')).value).toBe('flow');
    open('#/chats/new');
    expect((await field('Project')).value).toBe('p1');
  });

  it('is read again from the phone after a restart', async () => {
    open('#/new');
    await choose('Project', 'p2');
    vi.resetModules();
    const { lastChoice } = await import('../state/last-choice');
    expect(lastChoice.get().project).toBe('p2');
  });

  it('follows the project chosen on the Board', async () => {
    chooseProject('p2');
    open('#/new');
    expect((await field('Project')).value).toBe('p2');
    chooseProject(null);
    await waitFor(() => expect(screen.getByRole('combobox', { name: 'Project' })).toHaveProperty('value', 'p2'));
  });

  it('gives way to the first one when it is no longer offered', async () => {
    open('#/new');
    await choose('Project', 'p2');
    await choose('Who takes it', 'dev');
    open('#/new', { projects: [project('p1', ['flow']), project('p2', ['flow'])] });
    expect((await field('Project')).value).toBe('p2');
    expect((await field('Who takes it')).value).toBe('flow');
  });
});
