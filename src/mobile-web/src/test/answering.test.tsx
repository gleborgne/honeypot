// What a request shows before it is answered, and what is never sent by accident.

import { act, fireEvent, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { RequestView } from '../api/types/RequestView';
import type { StepState } from '../api/types/StepState';
import { screenFor } from '../app';
import { forgetReviews } from '../state/review-message';
import { parseRoute } from '../state/router';
import { renderMarkdown } from '../ui/markdown';
import { ARM_MS } from '../ui/sheet';
import { draw, gateway, type Route } from './gateway';
import { guided, REVIEW } from './guided';
import * as sample from './samples';

function open(view: RequestView, over: Record<string, Route> = {}) {
  forgetReviews();
  const hash = `#/requests/${view.card.id}`;
  const sent = gateway({ 'GET /api/board': sample.board, [`GET /api/requests/${view.card.id}`]: view, ...over });
  location.hash = hash;
  const drawn = draw(screenFor(parseRoute(hash)));
  return { sent, ...drawn };
}

const button = (name: string) => screen.getByRole<HTMLButtonElement>('button', { name });
const field = () => screen.getByRole<HTMLTextAreaElement>('textbox');
const answers = (sent: ReturnType<typeof gateway>) => sent.filter((call) => call.method === 'POST' && /\/(answer|corrections)$/.test(call.path));
const later = () => vi.setSystemTime(Date.now() + ARM_MS);

describe('a question', () => {
  it('has nothing ticked, and nothing to send until there is an answer', async () => {
    open(sample.question);
    await screen.findByLabelText('Monthly');
    expect(screen.getAllByRole<HTMLInputElement>('radio').some((radio) => radio.checked)).toBe(false);
    expect(button('Send the answer').disabled).toBe(true);
    fireEvent.change(field(), { target: { value: '  ' } });
    expect(button('Send the answer').disabled).toBe(true);
    fireEvent.change(field(), { target: { value: 'Neither' } });
    expect(button('Send the answer').disabled).toBe(false);
  });

  it('keeps the typed text when an option is ticked, and says which one leaves', async () => {
    const { sent } = open(sample.question);
    await screen.findByLabelText('Monthly');
    fireEvent.change(field(), { target: { value: 'Neither' } });
    fireEvent.click(screen.getByLabelText('Yearly'));
    expect(field().value).toBe('Neither');
    screen.getByText('Your text is kept here, but the ticked answer is what leaves.');
    fireEvent.click(button('Send the answer'));
    await screen.findByText('Answer sent.');
    expect(answers(sent)[0]?.body).toMatchObject({ text: 'Yearly' });
  });

  it('sends the words typed after a tick', async () => {
    const { sent } = open(sample.question);
    fireEvent.click(await screen.findByLabelText('Yearly'));
    fireEvent.change(field(), { target: { value: 'Both' } });
    expect(screen.getByLabelText<HTMLInputElement>('Yearly').checked).toBe(false);
    fireEvent.click(button('Send the answer'));
    await screen.findByText('Answer sent.');
    expect(answers(sent)[0]?.body).toMatchObject({ text: 'Both' });
  });

  it('tags the option its agent recommends, and sends it as it was written', async () => {
    const { sent } = open({ ...sample.question, question: { options: ['Monthly (Recommended)', 'Yearly'], seen: null } });
    fireEvent.click(await screen.findByLabelText(/^Monthly\s*Recommended$/));
    expect(screen.getAllByText('Recommended')).toHaveLength(1);
    fireEvent.click(button('Send the answer'));
    await screen.findByText('Answer sent.');
    expect(answers(sent)[0]?.body).toMatchObject({ text: 'Monthly (Recommended)' });
  });
});

describe('a permission', () => {
  const command = Array.from({ length: 8 }, (_, index) => `psql -f ${index}.sql`).join(' && ');
  const part = { ...sample.permission.permission!, says: 'Runs 8 commands in a row, in the folder api.', acts: ['psql -f 7.sql'], command };

  it('says what a long command does first, and shows it whole on demand', async () => {
    open({ ...sample.permission, permission: { ...part, command: `${command} && ${command}` } });
    const says = await screen.findByText('Runs 8 commands in a row, in the folder api.');
    const warning = screen.getByText('Deletes files');
    const more = button('Show the whole command');
    const follows = (one: Element, other: Element) => one.compareDocumentPosition(other) & Node.DOCUMENT_POSITION_FOLLOWING;
    expect(follows(says, warning)).toBeTruthy();
    expect(follows(warning, more)).toBeTruthy();
    screen.getByText('psql -f 7.sql');
    expect(more.getAttribute('aria-expanded')).toBe('false');
    fireEvent.click(more);
    expect(button('Fold the command').getAttribute('aria-expanded')).toBe('true');
  });

  it('does not fold a short one', async () => {
    open(sample.permission);
    await screen.findByText('rm -rf dist');
    expect(screen.queryByRole('button', { name: 'Show the whole command' })).toBeNull();
  });
});

describe('a review', () => {
  const blocked: RequestView = { ...sample.review, review: { ...sample.review.review!, blocking: 'The menu does not close.' } };

  it.each([
    ['Approve', 'approve', 'paste'],
    ['Ask for changes', 'request_changes', 'picker'],
  ])('sends the picture and message with %s', async (label, kind, source) => {
    const { sent } = open({
      ...sample.review,
      choices: sample.review.choices.map((choice) => ({ ...choice, confirm: null })),
    });
    const input = await screen.findByLabelText('Add a picture');
    const picture = new File([new Uint8Array([137, 80, 78, 71])], 'shot.png', { type: 'image/png' });
    if (source === 'paste') {
      fireEvent.paste(field(), { clipboardData: { files: [picture] } });
    } else {
      fireEvent.change(input, { target: { files: [picture] } });
    }
    await screen.findByRole('button', { name: 'Remove shot.png' });
    fireEvent.change(field(), { target: { value: 'See the screenshot.' } });
    fireEvent.click(button(label));
    await screen.findByText(kind === 'approve' ? 'Approved.' : 'Changes requested.');
    expect(answers(sent)[0]?.body).toMatchObject({
      kind,
      text: 'See the screenshot.',
      images: [{ name: 'shot.png', media_type: 'image/png', data: 'iVBORw==' }],
    });
  });

  it('says what follows above the buttons', async () => {
    open(sample.review);
    const next = await screen.findByText('Then the branch is merged.');
    expect(next.compareDocumentPosition(button('Approve')) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it('opens the message with the blocking point, and sends it with a second tap only', async () => {
    const { sent } = open(blocked);
    await screen.findByText('The reviewer approves');
    vi.useFakeTimers({ toFake: ['Date'] });
    fireEvent.click(button('Ask for changes'));
    expect(field().value).toBe('The menu does not close.');
    expect(document.activeElement).toBe(field());
    expect(screen.queryByRole('button', { name: 'Approve' })).toBeNull();
    fireEvent.click(button('Send the changes'));
    fireEvent.click(button('Cancel'));
    expect(answers(sent)).toEqual([]);
    fireEvent.change(field(), { target: { value: 'The menu does not close on Escape.' } });
    later();
    fireEvent.click(button('Send the changes'));
    await screen.findByText('Changes requested.');
    expect(answers(sent)[0]?.body).toMatchObject({ kind: 'request_changes', text: 'The menu does not close on Escape.' });
  });

  it('takes its own words back when the person gives up, not theirs', async () => {
    open(blocked);
    await screen.findByText('The reviewer approves');
    vi.useFakeTimers({ toFake: ['Date'] });
    fireEvent.click(button('Ask for changes'));
    later();
    fireEvent.click(button('Cancel'));
    expect(field().value).toBe('');
    fireEvent.click(button('Ask for changes'));
    fireEvent.change(field(), { target: { value: 'Mine' } });
    later();
    fireEvent.click(button('Cancel'));
    expect(field().value).toBe('Mine');
    button('Approve');
  });

  it('starts the message of a guided one the same way', async () => {
    const { sent } = open({ ...blocked, guided: true }, {
      [`GET ${REVIEW}`]: guided(),
      [`POST ${REVIEW}/draft`]: { revision: 4, conflict: null },
      [`POST ${REVIEW}/corrections`]: { done: { text: 'Sent', task: null }, refused: null },
    });
    await screen.findByText('Title 11');
    vi.useFakeTimers({ toFake: ['Date'] });
    fireEvent.click(button('Changes'));
    expect(field().value).toBe('The menu does not close.');
    fireEvent.click(button('Send the changes'));
    await act(async () => {});
    expect(answers(sent)).toEqual([]);
    later();
    fireEvent.click(button('Send the changes'));
    await screen.findByText('Sent');
    expect(answers(sent)[0]?.body).toMatchObject({ message: 'The menu does not close.' });
  });
});

describe('a failed step', () => {
  it('says what each answer does', async () => {
    const choices = [sample.choice('abort', 'Stop', { explains: 'The run ends here.' }), sample.choice('retry', 'Try again', { explains: 'The same step starts again.', primary: true })];
    open({ ...sample.review, card: { ...sample.permissionCard, id: 'r5', kind: 'step_failure', command: null }, review: null, choices });
    await screen.findByText('The run ends here.');
    screen.getByText('The same step starts again.');
  });
});

describe('the page of a task', () => {
  it('names its project and tells every state of a step', async () => {
    const states: StepState[] = ['done', 'running', 'waiting', 'stopped', 'failed', 'todo'];
    const steps = states.map((state) => ({ title: `Step ${state}`, detail: '', state }));
    gateway({ 'GET /api/tasks/t1': { ...sample.task, steps }, 'GET /api/tasks/t1/thread': sample.thread });
    draw(screenFor(parseRoute('#/tasks/t1')));
    fireEvent.click(await screen.findByRole('button', { name: /Steps/ }));
    const waiting = screen.getByText('Step waiting');
    expect(screen.getByRole('banner').textContent).toContain('website');
    expect(waiting.textContent).toContain('Waits for your answer');
    expect(screen.getByText('Step failed').textContent).toContain('Failed');
    expect(screen.getByText('Step stopped').textContent).toContain('Stopped on the way');
  });

  it('draws no bar while the work is corrected', async () => {
    const measure = { segments: [], words: 'Changes asked', others: [], mood: 'plain' };
    gateway({ 'GET /api/tasks/t1': { ...sample.task, stands: { ...sample.task.stands, measure } }, 'GET /api/tasks/t1/thread': sample.thread });
    const { container } = draw(screenFor(parseRoute('#/tasks/t1')));
    await screen.findByText('Changes asked');
    expect(container.querySelector('.gl-bar')).toBeNull();
  });
});

describe('a picture of a document', () => {
  it('that cannot be shown leaves its words, never its Markdown, and is not loaded', () => {
    const html = renderMarkdown('See ![The menu](images/menu (1).png) and ![](../shots/end.png "End") and ![Far](https://example.test/a.png).');
    expect(html).toContain('See The menu and end.png and Far.');
    expect(html).not.toContain('<img');
    expect(html).not.toContain('](');
  });
});
