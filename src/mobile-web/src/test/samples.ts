// What the PC would send, typed with the generated contract.

import type { AccountRow } from '../api/types/AccountRow';
import type { BoardView } from '../api/types/BoardView';
import type { ChatRow } from '../api/types/ChatRow';
import type { ChatView } from '../api/types/ChatView';
import type { Choice } from '../api/types/Choice';
import type { CompareView } from '../api/types/CompareView';
import type { DiffView } from '../api/types/DiffView';
import type { DocumentView } from '../api/types/DocumentView';
import type { LogbookPage } from '../api/types/LogbookPage';
import type { NewTaskChoices } from '../api/types/NewTaskChoices';
import type { QuestionView } from '../api/types/QuestionView';
import type { ReactedView } from '../api/types/ReactedView';
import type { RequestCard } from '../api/types/RequestCard';
import type { RequestView } from '../api/types/RequestView';
import type { TaskMenu } from '../api/types/TaskMenu';
import type { TaskRow } from '../api/types/TaskRow';
import type { SessionView } from '../api/types/SessionView';
import type { TaskView } from '../api/types/TaskView';
import type { ThreadView } from '../api/types/ThreadView';

export const accounts: AccountRow[] = [
  {
    id: 'claude',
    name: 'Claude',
    limits: [
      { name: '5 hours', used: 100, share: '100% used', level: 'full', when: 'resets today 14:30 · read 2 min ago' },
      { name: '1 week', used: null, share: 'unknown', level: 'unknown', when: 'read 2 d ago' },
    ],
    note: null,
  },
  { id: 'codex', name: 'Codex', limits: [], note: 'This account gives no limit.' },
];

export function choice(kind: Choice['kind'], label: string, over: Partial<Choice> = {}): Choice {
  return { kind, label, explains: null, primary: false, needs_text: false, confirm: null, blocked: null, ...over };
}

export const permissionCard: RequestCard = {
  id: 'r1',
  kind: 'permission',
  task: 't1',
  task_title: 'Ship the new pricing page',
  project: 'website',
  sentence: 'The agent wants to delete a folder.',
  command: 'rm -rf dist',
  since: 'since 10:30',
  overdue: false,
  quick: false,
  held: null,
  team: null,
};

export const questionCard: RequestCard = {
  ...permissionCard,
  id: 'r2',
  kind: 'question',
  sentence: 'Which price comes first?',
  command: null,
};

export const menu: TaskMenu = {
  project_id: 'p1',
  execution: 'run-a',
  credit: null,
  can_start: true,
  can_plan: true,
  planned: null,
  can_pause: true,
  can_resume: false,
  can_cancel: true,
  can_close: false,
  can_end_and_close: true,
  shelf: {
    snooze: [
      { hours: 1, label: '1 hour', back: 'back at 11:30' },
      { hours: 4, label: '4 hours', back: 'back at 14:30' },
    ],
    can_wake: false,
    can_pin: true,
    can_unpin: false,
    can_reopen: false,
  },
};

const row: TaskRow = {
  sources: [], warning: null, parallel: null, recap: [], recap_when: null, location: null,
  id: 't0',
  title: '',
  project: 'docs',
  sentence: '',
  mood: 'plain',
  circles: false,
  measure: null,
  chips: [],
  is_new: false,
  when: '18 min',
  request: null,
  more: null,
  pinned: false,
  menu,
};

export const board: BoardView = {
  projects: [],
  project: null,
  title: '1 waits for you',
  since: {
    when: 'yesterday, 18:40',
    news: [{ filter: 'decisions', text: '2 decisions', title: '2 decisions since yesterday', tasks: ['t1'] }],
    standing: [{ filter: 'circles', text: '1 goes in circles', title: '1 task goes in circles', tasks: ['t2'] }],
    story: null,
  },
  digest: { title: 'Since this morning', text: 'One task is [done](#/tasks/t2).' },
  turns: [
    { task: 't1', request: 'r1', holds: true },
    { task: 't1', request: 'r2', holds: true },
  ],
  requests: [permissionCard, questionCard],
  stopped: [],
  groups: [
    {
      kind: 'your_turn',
      title: 'Your turn',
      closes: [],
      rows: [
        {
          ...row,
          id: 't1',
          title: 'Ship the new pricing page',
          sentence: 'Allow the agent to delete a folder?',
          request: 'r1',
          more: 'and 1 other request',
        },
      ],
    },
    {
      kind: 'moving',
      title: 'Moving without you',
      closes: [],
      rows: [
        {
          ...row,
          id: 't2',
          title: 'Translate the docs',
          sentence: 'Goes in circles: the same test fails.',
          mood: 'alert',
          circles: true,
          measure: { segments: ['done', 'doing', 'todo', 'added'], words: '1 of 4 done, +1 step', count: '1/4', others: [], mood: 'plain' },
          chips: [{ kind: 'points', text: '2 points to do', mood: 'plain' }],
          is_new: true,
        },
      ],
    },
  ],
  filters: [
    {
      filter: null,
      chip: true,
      label: 'All',
      count: 2,
      title: null,
      nothing: null,
      sections: [
        { kind: 'your_turn', title: 'Your turn', count: '1', tasks: ['t1'] },
        { kind: 'moving', title: 'Moving without you', count: '1', tasks: ['t2'] },
      ],
    },
    {
      filter: 'yours',
      chip: true,
      label: 'Your turn',
      count: 1,
      title: '1 waits for you',
      nothing: null,
      sections: [{ kind: 'your_turn', title: 'Your turn', count: '1', tasks: ['t1'] }],
    },
    { filter: 'blocked', chip: true, label: 'Blocked', count: 0, title: null, nothing: 'No blocked task', sections: [] },
    {
      filter: 'circles',
      chip: false,
      label: 'In circles',
      count: 1,
      title: '1 task goes in circles',
      nothing: null,
      sections: [{ kind: 'moving', title: 'Moving without you', count: '1', tasks: ['t2'] }],
    },
  ],
  chats_waiting: 0,
  to_try: null,
};

export const permission: RequestView = {
  card: permissionCard,
  text: 'I need to **clean** before building.',
  permission: { says: 'Runs a command in the folder website.', acts: [], risk: 'Deletes files', command: 'rm -rf dist', facts: [{ label: 'Folder', value: 'website' }] },
  question: null,
  review: null,
  result: null,
  plan: null,
  hand_edits: null,
  guided: false,
  choices: [
    choice('deny', 'Deny'),
    choice('allow', 'Allow', {
      primary: true,
      confirm: { title: 'You cannot undo this', text: 'The folder is deleted.', button: 'Yes, allow once' },
    }),
  ],
};

export const question: RequestView = {
  card: questionCard,
  text: '',
  permission: null,
  question: { options: ['Monthly', 'Yearly'], seen: null },
  review: null,
  result: null,
  plan: null,
  hand_edits: null,
  guided: false,
  choices: [choice('reply', 'Send the answer', { primary: true, needs_text: true })],
};

export const review: RequestView = {
  card: { ...permissionCard, id: 'r3', kind: 'review', sentence: 'The work is ready.', command: null },
  text: '',
  permission: null,
  question: null,
  review: {
    verdict: 'The reviewer approves',
    approved: true,
    summary: 'Two pages added.',
    criteria: [{ text: 'Tests pass', met: true, proof: '12 passed' }],
    files: 4,
    added: 86,
    removed: 12,
    seen: 'abc123',
    next: 'Then the branch is merged.',
    unreadable: null,
    blocking: null,
  },
  result: null,
  plan: null,
  hand_edits: null,
  guided: false,
  choices: [choice('request_changes', 'Ask for changes', { needs_text: true }), choice('approve', 'Approve', { primary: true })],
};

export const plan: RequestView = {
  card: { ...permissionCard, id: 'r4', kind: 'plan_review', sentence: 'Read the plan.', command: null },
  text: '',
  permission: null,
  question: null,
  review: null,
  result: null,
  plan: { title: 'Plan', steps: ['Write the page'], criteria: ['It loads fast'] },
  hand_edits: null,
  guided: false,
  choices: [choice('approve', 'Approve', { primary: true })],
};

export const task: TaskView = {
  summary_through: '', summary_changes: [], summary_details: [],
  id: 't1',
  title: 'Ship the new pricing page',
  project: 'website',
  ...menu,
  tone: 'going',
  ask: null,
  questions: [],
  standing: null,
  result: null,
  latest_report: null,
  logbook: null,
  circles: null,
  stands: {
    sentence: 'The page loads.',
    mood: 'plain',
    when: 'at 10:24',
    measure: { segments: ['done', 'doing', 'todo'], words: '1 of 3 done', count: '1/3', others: [], mood: 'plain' },
    tests: '212 tests passed',
    tests_failed: false,
  },
  steps: [
    { title: 'Plan', detail: '', state: 'done' },
    { title: 'Build', detail: 'images', state: 'running' },
    { title: 'Review', detail: '', state: 'todo' },
  ],
  now: { words: 'Step 2 of 3', name: 'Build' },
  agents: [{ name: 'builder', does: 'Writing CSS, 2 min', working: true, circles: false, place: { execution: 'run-a', agent: 'builder' } }],
  crew: [
    {
      kind: 'working',
      title: 'At work',
      agents: [{ place: { execution: 'run-a', agent: 'builder' }, name: 'builder', line: 'Writing CSS', when: '2 min', state: 'working', circles: false }],
    },
    {
      kind: 'over',
      title: 'Over',
      agents: [{ place: { execution: 'run-a', agent: 'planner' }, name: 'planner', line: 'Plan', when: '10:02', state: 'done', circles: false }],
    },
  ],
  documents: [{ name: 'plan.md', title: 'The plan' }],
  points: null,
  has_review_entry: false,
  team: null,
  description: 'A clearer pricing page.',
  can_write: true,
  accepts_images: true,
  can_add_agent: true,
};

export const thread: ThreadView = {
  blocks: [
    { type: 'event', id: '1', text: 'Task started', alert: false },
    { type: 'theirs', id: '2', author: 'builder', agent: { execution: 'run-a', agent: 'builder' }, stamp: '10:05', text: 'I am on it.', images: [] },
    { type: 'mine', id: '3', stamp: '10:06', text: 'Keep it short', images: [], waiting: true, unread: null },
    { type: 'document', id: '4', name: 'plan.md', title: 'The plan' },
    { type: 'answered', id: '5', question: 'Run tests?', answer: 'Allowed', by: 'You', stamp: '10:07' },
    { type: 'ask', id: '6', request: 'r1', text: 'Delete dist?', command: 'rm -rf dist', choices: [] },
  ],
  cut: false,
  can_write: true,
  accepts_images: true,
  busy: false,
};

export const chatRow: ChatRow = {
  id: 'c1',
  title: 'About the build',
  project: 'website',
  project_id: 'p1',
  agent: 'Claude',
  when: '09:40',
  busy: false,
  waiting: true,
};

export const session: SessionView = { model: 'Claude Opus', effort: 'medium', rights: 'Follows the rules', can_change_model: true, can_change_effort: true, can_stop: false };

export const chat: ChatView = {
  row: chatRow,
  session,
  credit: null,
  thread: {
    ...thread,
    blocks: [
      {
        type: 'ask',
        id: '1',
        request: 'p1',
        text: 'Run the build?',
        command: 'npm run build',
        choices: [choice('deny', 'Deny'), choice('allow', 'Allow', { primary: true })],
      },
    ],
  },
};

export const newTaskChoices: NewTaskChoices = {
  projects: [
    { id: 'p1', name: 'website', runners: [{ id: 'flow', name: 'Build and review', description: 'Two agents.', confirm: null, revision: 'rev-1' }], agent_review: null },
    { id: 'p2', name: 'empty', runners: [], agent_review: null },
  ],
};

export const diff: DiffView = {
  files: [
    {
      path: 'src/price.ts',
      added: 1,
      removed: 1,
      lines: [
        { kind: 'hunk', text: '@@ -1 +1 @@' },
        { kind: 'removed', text: 'const price = 1;' },
        { kind: 'added', text: 'const price = 2;' },
      ],
    },
  ],
  cut: true,
  seen: 'abc123',
};

export const asked: QuestionView = {
  mark: 'mark-1',
  document: 'plan.md',
  id: 'q1',
  title: 'To decide',
  detail: 'Does not block the work',
  mood: 'plain',
  text: 'Keep Alt + M?',
  why: null,
  asked: 'Asked by Dev, in The plan, version 2',
  choices: [
    { id: 'keep', label: 'Keep', recommended: 'recommended' },
    { id: 'remove', label: 'Remove', recommended: null },
  ],
  answered: null,
};

export const document: DocumentView = {
  title: 'The plan',
  text: '# The plan\n\nA fix can change this page.\n\nThe tests cover both.',
  version: 2,
  version_label: 'Version 2',
  signed: 'Dev, at 10:20',
  stale: 'The code changed 3 times since',
  old: null,
  versions: [
    { version: 2, title: 'Version 2', detail: 'Dev, at 10:20', shown: true },
    { version: 1, title: 'Version 1', detail: 'Dev, at 09:12', shown: false },
  ],
  essential: { title: 'The essential', text: 'Six steps.' },
  since: { title: 'Since you last read it', from: 'version 1', text: 'The reader comes first.', see: 'See the change', version: 1 },
  decide: { title: 'To decide', left: '1 left of 1', cards: [asked] },
  gestures: [
    { kind: 'note', label: 'Note it for me', detail: 'In the notes of the task', title: 'Note it', placeholder: 'A word', send: 'Keep' },
    { kind: 'ask', label: 'Ask about it', detail: 'Goes to Dev', title: 'Ask Dev about it', placeholder: 'Your question', send: 'Send to Dev' },
  ],
};

export const oldDocument: DocumentView = {
  ...document,
  text: 'The first text.',
  version: 1,
  version_label: 'Version 1',
  stale: null,
  old: { text: 'You read an old version.', go: 'Go to version 2' },
  versions: document.versions.map((line) => ({ ...line, shown: line.version === 1 })),
  since: null,
  decide: null,
  gestures: [],
};

export const compared: CompareView = {
  version: 2,
  document: 'The plan',
  text: 'Version 2, compared with version 1',
  title: 'What changed',
  detail: '1 passage changed.',
  leave: 'Leave the comparison',
  parts: [
    { kind: 'heading', text: '# The plan' },
    { kind: 'same', label: '1 part without a change', text: 'The menu.' },
    {
      kind: 'changed',
      words: [
        { change: 'same', text: '- The reader comes ' },
        { change: 'removed', text: 'last.' },
        { change: 'added', text: 'before all.' },
      ],
    },
  ],
};

export const reacted: ReactedView = {
  text: 'Sent to Dev',
  undo: 'Take back',
  undone: 'Taken back',
  made: { kind: 'message', execution: 'run-a', agent: 'dev', id: 'm1' },
};

const batch = { when: 'at 10:24', took: '42 min', stopped: null, author: '', facts: [], writing: null, write: 'Correct this card', redo: null };

export const logbook: LogbookPage = {
  current: { text: 'Batch 3 under way. 1 agent at work.', asked: null, turns: true },
  batches: [
    {
      ...batch,
      id: 'run-2',
      number: 2,
      title: 'Batch 2: the menu',
      redo: { title: 'Write this card again', erases: { text: 'Your correction will be lost.', redo: 'Write it again', keep: 'Keep mine' } },
      folded: null,
      open: true,
      rows: [{ label: 'Done', lines: [{ text: 'The menu answers the keyboard.', answer: null, when: null }] }],
    },
    {
      ...batch,
      id: 'run-1',
      number: 1,
      title: 'Batch 1: the plan',
      folded: 'The plan is ready.',
      open: false,
      rows: [{ label: 'To decide', lines: [{ text: 'Keep Alt + M?', answer: 'Yes', when: 'at 09:50' }] }],
    },
  ],
  more: null,
  unavailable: null,
};
