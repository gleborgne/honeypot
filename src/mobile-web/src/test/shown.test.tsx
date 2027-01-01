// An answer is about what was on the screen: the code, the documents, the question, the passage.
// What the PC wrote meanwhile is told, and never answered by accident.

import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import type { DocumentView } from '../api/types/DocumentView';
import type { QuestionView } from '../api/types/QuestionView';
import { screenFor } from '../app';
import { REST_MS } from '../state/passage';
import { forgetPointWords } from '../state/points-done';
import { refresh } from '../state/resource';
import { forgetReviews } from '../state/review-message';
import { parseRoute } from '../state/router';
import { draw, gateway, type Route, type Sent } from './gateway';
import { guided, request, REQUEST, REVIEW } from './guided';
import * as sample from './samples';

const PLAN = '/api/tasks/t1/documents/plan.md';
const ANSWERS = '/api/tasks/t1/answers';
const JUDGE = '/api/tasks/t1/points/11/judge';
const MOVED = 'The code changed since you looked. Open the changes again to decide.';

const reads: Record<string, Route> = {
  [`GET ${REQUEST}`]: request,
  [`GET ${REVIEW}`]: guided(),
  [`GET ${REQUEST}/diff`]: sample.diff,
  [`GET ${PLAN}`]: sample.document,
};

function open(hash: string, routes: Record<string, Route> = {}) {
  forgetReviews();
  forgetPointWords();
  const sent = gateway({ ...reads, ...routes });
  return { sent, ...show(hash) };
}
function show(hash: string) {
  location.hash = hash;
  return draw(screenFor(parseRoute(hash)));
}

const again = () =>
  act(async () => {
    refresh();
    await new Promise((end) => setTimeout(end, 0));
  });
const tap = async (name: string | RegExp) => fireEvent.click(await screen.findByRole('button', { name }));
const field = () => within(screen.getByRole('dialog')).getByRole<HTMLTextAreaElement>('textbox');
const posts = (sent: Sent[], path: string) => sent.filter((call) => call.method === 'POST' && call.path === path);

afterEach(() => getSelection()?.removeAllRanges());

describe('a guided review whose code changed on the PC', () => {
  const done = { done: { text: 'Sent', task: null }, refused: null };
  const refused = {
    done: null,
    refused: {
      text: 'The code moved.',
      ways: [
        { way: 'look', label: 'Look again' },
        { way: 'send_anyway', label: 'Approve anyway' },
      ],
      open: null,
    },
  };
  const newer = guided({ seen: 'code-2', documents: { 'plan.md': 3 } });

  it('is approved as it was shown, then as it is once that is said', async () => {
    let view = guided();
    let tries = 0;
    const { sent } = open('#/requests/r3', { [`GET ${REVIEW}`]: () => view, [`POST ${REVIEW}/approve`]: () => (tries++ === 0 ? refused : done) });
    await screen.findByText('Title 11');
    view = newer;
    await again();
    screen.getByText(MOVED);
    await tap('Approve');
    await screen.findByText('The code moved.');
    expect(posts(sent, `${REVIEW}/approve`)[0]?.body).toMatchObject({ seen: 'code-1', documents: { 'plan.md': 2 } });
    await tap('Approve anyway');
    await screen.findByText('Sent');
    expect(posts(sent, `${REVIEW}/approve`)[1]?.body).toMatchObject({ seen: 'code-2', documents: { 'plan.md': 3 } });
  });

  it('never sends a code that came after the yes', async () => {
    let view = guided();
    let tries = 0;
    const { sent } = open('#/requests/r3', { [`GET ${REVIEW}`]: () => view, [`POST ${REVIEW}/approve`]: () => (tries++ < 2 ? refused : done) });
    await screen.findByText('Title 11');
    view = newer;
    await again();
    await tap('Approve');
    await screen.findByText('The code moved.');
    // Somebody writes once more, and nobody read it yet.
    view = guided({ seen: 'code-3' });
    await tap('Approve anyway');
    await waitFor(() => expect(posts(sent, `${REVIEW}/approve`)).toHaveLength(2));
    expect(posts(sent, `${REVIEW}/approve`)[1]?.body).toMatchObject({ seen: 'code-2' });
    expect(screen.queryByText('Sent')).toBeNull();
  });

  it('is about the new code once its changes were opened', async () => {
    let view = guided();
    const first = open('#/requests/r3', {
      [`GET ${REVIEW}`]: () => view,
      [`GET ${REQUEST}/diff`]: { ...sample.diff, seen: 'code-2' },
      [`POST ${REVIEW}/corrections`]: done,
      [`POST ${REVIEW}/draft`]: { revision: 4, conflict: null },
    });
    await screen.findByText('Title 11');
    view = newer;
    await again();
    first.unmount();
    const diff = show('#/requests/r3/diff');
    await screen.findByText('src/price.ts');
    diff.unmount();
    show('#/requests/r3');
    await tap('Changes');
    expect(screen.queryByText(MOVED)).toBeNull();
    fireEvent.change(field(), { target: { value: 'Shorter' } });
    await tap('Send the changes');
    await screen.findByText('Sent');
    expect(posts(first.sent, `${REVIEW}/corrections`)[0]?.body).toMatchObject({ seen: 'code-2', documents: { 'plan.md': 3 } });
  });

  it.each([
    ['Approve', 'approve'],
    ['Changes', 'corrections'],
  ])('keeps the documents that go with the code of its changes, not those read before: %s', async (gesture, path) => {
    let view = guided();
    const first = open('#/requests/r3', {
      [`GET ${REVIEW}`]: () => view,
      [`GET ${REQUEST}/diff`]: { ...sample.diff, seen: 'code-2' },
      [`POST ${REVIEW}/${path}`]: done,
      [`POST ${REVIEW}/draft`]: { revision: 4, conflict: null },
    });
    await screen.findByText('Title 11');
    first.unmount();
    // The review is still the old one in memory when its changes, then itself, are on screen.
    view = newer;
    const diff = show('#/requests/r3/diff');
    await screen.findByText('src/price.ts');
    diff.unmount();
    show('#/requests/r3');
    await waitFor(() => expect(first.sent.filter((call) => call.method === 'GET' && call.path === REVIEW)).toHaveLength(2));
    await again();
    expect(screen.queryByText(MOVED)).toBeNull();
    await tap(gesture);
    if (path === 'corrections') {
      fireEvent.change(field(), { target: { value: 'Shorter' } });
      await tap('Send the changes');
    }
    await screen.findByText('Sent');
    expect(posts(first.sent, `${REVIEW}/${path}`)[0]?.body).toMatchObject({ seen: 'code-2', documents: { 'plan.md': 3 } });
  });

  it('is judged request by request on the code that was shown, as a gesture of the review', async () => {
    let view = guided();
    const { sent } = open('#/requests/r3/review/11', { [`GET ${REVIEW}`]: () => view, [`POST ${JUDGE}`]: { done: null } });
    await screen.findByText('Title 11');
    view = newer;
    await again();
    screen.getByText(MOVED);
    await tap('It is good');
    await waitFor(() => expect(posts(sent, JUDGE)[0]?.body).toMatchObject({ good: true, seen: 'code-1', request: 'r3' }));
  });

  it('stays on the summary when only its points moved', async () => {
    const settled = { done: null, refused: { text: 'No point is open.', ways: [{ way: 'look', label: 'Look again' }], open: null } };
    open('#/requests/r3', { [`POST ${REVIEW}/approve`]: settled });
    await tap('Approve');
    await tap('Look again');
    await waitFor(() => expect(screen.queryByText('No point is open.')).toBeNull());
    await again();
    expect(location.hash).toBe('#/requests/r3');
  });
});

describe('a request of a review', () => {
  it('names the review with the gestures of its menu', async () => {
    const [first, ...others] = guided().pages;
    const page = { ...first!, menu: [{ kind: 'drop' as const, label: 'Set aside', dark: false }] };
    const { sent } = open('#/requests/r3/review/11', { [`GET ${REVIEW}`]: guided({ pages: [page, ...others] }), 'POST /api/tasks/t1/points/11/act': { done: null } });
    await tap('Other choices');
    await tap('Set aside');
    await waitFor(() => expect(posts(sent, '/api/tasks/t1/points/11/act')[0]?.body).toMatchObject({ gesture: 'drop', request: 'r3' }));
  });
});

describe('a question written again while it is answered', () => {
  const asks = (over: Partial<QuestionView>): DocumentView => ({
    ...sample.document,
    decide: { title: 'To decide', left: '1 left of 1', cards: [{ ...sample.asked, ...over }] },
  });

  it('takes the words for the one that was read, keeps them, and shows the new one', async () => {
    let shown = asks({});
    const { sent } = open('#/tasks/t1/documents/plan.md', { [`GET ${PLAN}`]: () => shown });
    await tap('Answer another way');
    fireEvent.change(field(), { target: { value: 'Only on the PC' } });
    shown = asks({ text: 'Drop Alt + M?', mark: 'mark-2' });
    await again();
    // The sheet still says what is being answered.
    within(screen.getByRole('dialog')).getByText('Keep Alt + M?');
    await new Promise((end) => setTimeout(end, 700));
    await tap('Use this answer');
    await screen.findByText('The question changed since you read it.');
    await tap('See the question again');
    expect(screen.queryByRole('dialog')).toBeNull();
    screen.getByText('Drop Alt + M?');
    await tap('Answer another way');
    expect(field().value).toBe('Only on the PC');
    await new Promise((end) => setTimeout(end, 700));
    await tap('Use this answer');
    await tap('Send my answer');
    await waitFor(() => expect(posts(sent, ANSWERS)[0]?.body).toEqual({ answers: [{ document: 'plan.md', question: 'q1', text: 'Only on the PC', mark: 'mark-2' }] }));
  });

  it('drops the choice made for the one before', async () => {
    let shown = asks({});
    open('#/tasks/t1/documents/plan.md', { [`GET ${PLAN}`]: () => shown });
    fireEvent.click(await screen.findByRole('radio', { name: /^Keep/ }));
    await screen.findByRole('button', { name: 'Send my answer' });
    shown = asks({ text: 'Drop Alt + M?', mark: 'mark-2' });
    await again();
    expect(screen.queryByRole('button', { name: 'Send my answer' })).toBeNull();
  });

  it('does not take a tap meant for the one before', async () => {
    let shown = asks({});
    const { sent } = open('#/tasks/t1/documents/plan.md', { [`GET ${PLAN}`]: () => shown });
    await screen.findByText('Keep Alt + M?');
    shown = asks({ text: 'Drop Alt + M?', mark: 'mark-2' });
    await again();
    fireEvent.click(await screen.findByRole('radio', { name: /^Keep/ }));
    expect(screen.queryByRole('button', { name: 'Send my answer' })).toBeNull();
    expect(posts(sent, ANSWERS)).toEqual([]);
  });
});

describe('words typed about a passage', () => {
  async function choose(text: string) {
    const node = await screen.findByText(text);
    await act(async () => {
      getSelection()!.selectAllChildren(node);
      document.dispatchEvent(new Event('selectionchange'));
      await new Promise((resolve) => setTimeout(resolve, REST_MS + 50));
    });
  }

  it('never show up under another passage nor another gesture', async () => {
    open('#/tasks/t1/documents/plan.md');
    await choose('A fix can change this page.');
    await tap(/Ask about it/);
    fireEvent.change(field(), { target: { value: 'Which one?' } });
    await tap('Close');
    await tap(/Note it/);
    expect(field().value).toBe('');
    await tap('Close');
    await choose('The tests cover both.');
    await tap(/Ask about it/);
    expect(field().value).toBe('');
    await tap('Close');
    await choose('A fix can change this page.');
    await tap(/Ask about it/);
    expect(field().value).toBe('Which one?');
  });

  it('go with the version the passage was chosen in', async () => {
    let shown: DocumentView = sample.document;
    const { sent } = open('#/tasks/t1/documents/plan.md', { [`GET ${PLAN}`]: () => shown, [`POST ${PLAN}/react`]: sample.reacted });
    await choose('A fix can change this page.');
    await tap(/Ask about it/);
    fireEvent.change(field(), { target: { value: 'Which one?' } });
    shown = { ...sample.document, version: 3 };
    await again();
    await tap('Send to Dev');
    await waitFor(() => expect(posts(sent, `${PLAN}/react`)[0]?.body).toMatchObject({ version: 2 }));
  });
});

describe('a comparison of a document that is written again', () => {
  it('shows the explanation of the version on the screen only', async () => {
    let version = 2;
    const { sent } = open('#/tasks/t1/documents/plan.md/compare/1', {
      [`GET ${PLAN}/compare/1`]: () => ({ ...sample.compared, version, detail: `Changes of version ${version}.` }),
      [`POST ${PLAN}/explain/1`]: () => ({ version, detail: `Said of version ${version}.`, text: `Words about ${version}.` }),
    });
    await screen.findByText('Words about 2.');
    version = 3;
    act(() => refresh());
    await screen.findByText('Words about 3.');
    expect(screen.queryByText('Words about 2.')).toBeNull();
    screen.getByText('Said of version 3.');
    expect(posts(sent, `${PLAN}/explain/1`)).toHaveLength(2);
  });

  it('drops an explanation about another version', async () => {
    open('#/tasks/t1/documents/plan.md/compare/1', {
      [`GET ${PLAN}/compare/1`]: sample.compared,
      [`POST ${PLAN}/explain/1`]: { version: 3, detail: 'Said of version 3.', text: 'Words about 3.' },
    });
    await screen.findByText('1 passage changed.');
    await again();
    expect(screen.queryByText('Words about 3.')).toBeNull();
    screen.getByText('1 passage changed.');
  });
});
