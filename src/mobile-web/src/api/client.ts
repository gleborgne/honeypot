// The routes of the gateway (docs/MOBILE-BUILD.md), typed.

import { get, post, setDeviceKey, tell } from './http';
import type { AnswerBody } from './types/AnswerBody';
import type { BoardView } from './types/BoardView';
import type { BranchesView } from './types/BranchesView';
import type { ChatRow } from './types/ChatRow';
import type { ChatView } from './types/ChatView';
import type { ControlBody } from './types/ControlBody';
import type { Created } from './types/Created';
import type { DiffView } from './types/DiffView';
import type { DocumentView } from './types/DocumentView';
import type { MessageBody } from './types/MessageBody';
import type { NewChatBody } from './types/NewChatBody';
import type { NewTaskBody } from './types/NewTaskBody';
import type { NewTaskChoices } from './types/NewTaskChoices';
import type { PairBody } from './types/PairBody';
import type { Paired } from './types/Paired';
import type { RequestView } from './types/RequestView';
import type { RunnerChoice } from './types/RunnerChoice';
import type { SeenView } from './types/SeenView';
import type { Session } from './types/Session';
import type { StartBody } from './types/StartBody';
import type { TaskView } from './types/TaskView';
import type { ThreadView } from './types/ThreadView';
import type { UndoSeenBody } from './types/UndoSeenBody';

const enc = encodeURIComponent;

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
  hideAlert: (id: string) => post(`/api/alerts/${enc(id)}/hide`),
  request: (id: string) => get<RequestView>(`/api/requests/${enc(id)}`),
  requestDiff: (id: string) => get<DiffView>(`/api/requests/${enc(id)}/diff`),
  answer: (id: string, body: AnswerBody) => post(`/api/requests/${enc(id)}/answer`, body),
  task: (id: string) => get<TaskView>(`/api/tasks/${enc(id)}`),
  taskOpened: (id: string) => tell(`/api/tasks/${enc(id)}/opened`),
  branches: (id: string) => get<BranchesView>(`/api/tasks/${enc(id)}/branches`),
  thread: (id: string) => get<ThreadView>(`/api/tasks/${enc(id)}/thread`),
  taskMessage: (id: string, body: MessageBody) => post(`/api/tasks/${enc(id)}/messages`, body),
  document: (id: string, name: string) => get<DocumentView>(`/api/tasks/${enc(id)}/documents/${enc(name)}`),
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
