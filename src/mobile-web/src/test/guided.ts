// A guided review as the PC gives it, for the tests of its screens.

import type { GuidedRequest } from '../api/types/GuidedRequest';
import type { GuidedView } from '../api/types/GuidedView';
import type { RequestView } from '../api/types/RequestView';
import { review as sample } from './samples';

export const REQUEST = '/api/requests/r3';
export const REVIEW = `${REQUEST}/review`;
export const request: RequestView = { ...sample, review: null, choices: [], guided: true };

export function page(point: number, next: number | null): GuidedRequest {
  return {
    point,
    name: `Point ${point}`,
    title: `Title ${point}`,
    state: 'to_check',
    word: 'to review',
    asked_title: 'Your request',
    sent_back: null,
    asked: null,
    place: null,
    pictures: [],
    answer_title: 'Answer from Dev',
    answer: 'Done.',
    proof_title: null,
    proof: null,
    shown: [],
    agent: null,
    criteria: [],
    opinion: null,
    buttons: [
      { kind: 'good', label: 'It is good', dark: true },
      { kind: 'redo', label: 'Do again', dark: false },
    ],
    menu: [],
    form: { title: 'Do again', text: '', placeholder: 'What is wrong', save: 'Note', cancel: 'Cancel', foot: 'Leaves with the changes.', pictures: [], words: { photo: 'Photo', other: 'Another', remove: 'Remove' } },
    progress: { text: `request ${point - 10} of 2`, at: point - 10, done: [false, false] },
    code: { title: 'Code changed', count: null, summary: null, mixed: null, notes: [], files: [], open: null },
    next,
  };
}

export function guided(over: Partial<GuidedView> = {}): GuidedView {
  return {
    card: sample.card,
    subtitle: 'Website, review',
    batch: null,
    requests: {
      title: 'Your requests',
      count: '2',
      rows: [
        { point: 11, number: 11, title: 'Title 11', state: 'to_check', word: 'to review', moved: null },
        { point: 12, number: 12, title: 'Title 12', state: 'to_check', word: 'to review', moved: null },
      ],
      folded: { text: '1 unchanged since you agreed', rows: [{ point: 9, number: 9, title: 'Old one', state: 'unchanged', word: 'unchanged', moved: null }] },
    },
    rest: null,
    criteria: null,
    pages: [page(11, 12), page(12, null)],
    parts: [],
    whole: 'All the code',
    foot: { text: null, approve: { label: 'Approve', dark: false, enabled: true }, corrections: { label: 'Changes', dark: false, enabled: true } },
    corrections: { title: 'Ask for changes', placeholder: 'Message', write_first: true, also: 'Leave too', leaving: [], edits: null, stays: null, send: 'Send the changes', why_without_message: 'Write what to change.', cancel: 'Cancel' },
    open: null,
    draft: { message: '', revision: 3 },
    seen: 'code-1',
    documents: { 'plan.md': 2 },
    held: null,
    unreadable: null,
    confirm_approve: null,
    confirm_changes: null,
    ...over,
  };
}
