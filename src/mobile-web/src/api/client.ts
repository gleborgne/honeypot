// The routes of the gateway (docs/MOBILE-BUILD.md), typed.

import { get, post, setDeviceKey, tell } from './http';
import type { AnswerBody } from './types/AnswerBody';
import type { BoardView } from './types/BoardView';
import type { BranchesView } from './types/BranchesView';
import type { ChatRow } from './types/ChatRow';
import type { ChatView } from './types/ChatView';
import type { CompareView } from './types/CompareView';
import type { ControlBody } from './types/ControlBody';
import type { Created } from './types/Created';
import type { DiffView } from './types/DiffView';
import type { DocumentView } from './types/DocumentView';
import type { ExplainedView } from './types/ExplainedView';
import type { MadeView } from './types/MadeView';
import type { MessageBody } from './types/MessageBody';
import type { NewChatBody } from './types/NewChatBody';
import type { NewTaskBody } from './types/NewTaskBody';
import type { NewTaskChoices } from './types/NewTaskChoices';
import type { PairBody } from './types/PairBody';
import type { Paired } from './types/Paired';
import type { QuestionAnswerBody } from './types/QuestionAnswerBody';
import type { ReactBody } from './types/ReactBody';
import type { ReactedView } from './types/ReactedView';
import type { RequestView } from './types/RequestView';
import type { RunnerChoice } from './types/RunnerChoice';
import type { SeenView } from './types/SeenView';
import type { Session } from './types/Session';
import type { StartBody } from './types/StartBody';
import type { StoryView } from './types/StoryView';
import type { TaskView } from './types/TaskView';
import type { ThreadView } from './types/ThreadView';
import type { UndoSeenBody } from './types/UndoSeenBody';

const enc = encodeURIComponent;
const documentPath = (id: string, name: string) => `/api/tasks/${enc(id)}/documents/${enc(name)}`;

export const api = {
  strings: () => get<Record<string, string>>('/api/strings'),
  session: () => get<Session>('/api/session'),
  /** The key is given once: it is kept before anything else is asked. */
  pair: async (body: PairBody) => {
    const paired = await post<Paired>('/api/pair', body);
    setDeviceKey(paired.key);
    return paired.session;
  },
  unpair: () => post('/api/unpair'),
  board: () => get<BoardView>('/api/board'),
  /** Somebody looks at the page. */
  present: () => tell('/api/visit/present'),
  seen: () => post<SeenView>('/api/visit/seen'),
  undoSeen: (mark: string) => post('/api/visit/undo', { mark } satisfies UndoSeenBody),
  /** The concierge writes it: it takes its time. */
  story: () => post<StoryView>('/api/story'),
  hideAlert: (id: string) => post(`/api/alerts/${enc(id)}/hide`),
  request: (id: string) => get<RequestView>(`/api/requests/${enc(id)}`),
  requestDiff: (id: string) => get<DiffView>(`/api/requests/${enc(id)}/diff`),
  answer: (id: string, body: AnswerBody) => post(`/api/requests/${enc(id)}/answer`, body),
  task: (id: string) => get<TaskView>(`/api/tasks/${enc(id)}`),
  taskOpened: (id: string) => tell(`/api/tasks/${enc(id)}/opened`),
  branches: (id: string) => get<BranchesView>(`/api/tasks/${enc(id)}/branches`),
  thread: (id: string) => get<ThreadView>(`/api/tasks/${enc(id)}/thread`),
  taskMessage: (id: string, body: MessageBody) => post(`/api/tasks/${enc(id)}/messages`, body),
  /** `version` null: the newest one. */
  document: (id: string, name: string, version: number | null) =>
    get<DocumentView>(`${documentPath(id, name)}${version === null ? '' : `/versions/${version}`}`),
  /** Somebody read this version. */
  documentRead: (id: string, name: string, version: number) => tell(`${documentPath(id, name)}/read/${version}`),
  compare: (id: string, name: string, from: number) => get<CompareView>(`${documentPath(id, name)}/compare/${from}`),
  explain: (id: string, name: string, from: number) => post<ExplainedView>(`${documentPath(id, name)}/explain/${from}`),
  answerQuestion: (id: string, name: string, question: string, body: QuestionAnswerBody) =>
    post(`${documentPath(id, name)}/questions/${enc(question)}/answer`, body),
  react: (id: string, name: string, body: ReactBody) => post<ReactedView>(`${documentPath(id, name)}/react`, body),
  undoReaction: (id: string, made: MadeView) => post(`/api/tasks/${enc(id)}/reactions/undo`, made),
  diff: (id: string) => get<DiffView>(`/api/tasks/${enc(id)}/diff`),
  control: (id: string, body: ControlBody) => post(`/api/tasks/${enc(id)}/control`, body),
  newTaskChoices: () => get<NewTaskChoices>('/api/new-task'),
  createTask: (body: NewTaskBody) => post<Created>('/api/tasks', body),
  taskRunners: (id: string) => get<RunnerChoice[]>(`/api/tasks/${enc(id)}/runners`),
  startTask: (id: string, body: StartBody) => post(`/api/tasks/${enc(id)}/start`, body),
  chats: () => get<ChatRow[]>('/api/chats'),
  createChat: (body: NewChatBody) => post<Created>('/api/chats', body),
  chat: (id: string) => get<ChatView>(`/api/chats/${enc(id)}`),
  chatMessage: (id: string, body: MessageBody) => post(`/api/chats/${enc(id)}/messages`, body),
  chatAnswer: (id: string, request: string, body: AnswerBody) =>
    post(`/api/chats/${enc(id)}/requests/${enc(request)}/answer`, body),
  stopChat: (id: string) => post(`/api/chats/${enc(id)}/stop`),
};
