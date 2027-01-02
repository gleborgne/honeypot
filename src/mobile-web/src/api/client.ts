// The routes of the gateway (docs/MOBILE-BUILD.md), typed.

import { type ReadTiming, ask, get, post, postOnce, setDeviceKey, startFrom, tell, patience } from './http';
import type { PushKey } from './types/PushKey';
import type { PushState } from './types/PushState';
import type { ImportedTicket } from './types/ImportedTicket';
import type { NoteBody } from './types/NoteBody';
import type { NoteDraftView } from './types/NoteDraftView';
import type { TicketAccountView } from './types/TicketAccountView';
import type { TicketImportBody } from './types/TicketImportBody';
import type { TicketSearchBody } from './types/TicketSearchBody';
import type { TicketsFound } from './types/TicketsFound';
import type { GuidedAnswer } from './types/GuidedAnswer';
import type { GuidedApproveBody } from './types/GuidedApproveBody';
import type { GuidedCorrectionsBody } from './types/GuidedCorrectionsBody';
import type { GuidedDraftBody } from './types/GuidedDraftBody';
import type { GuidedSaved } from './types/GuidedSaved';
import type { GuidedView } from './types/GuidedView';
import { talkPath, type Talk } from '../state/talk';
import type { CreditBody } from './types/CreditBody';
import type { EditMessageBody } from './types/EditMessageBody';
import type { EngineBody } from './types/EngineBody';
import type { EngineView } from './types/EngineView';
import type { NameBody } from './types/NameBody';
import type { RequestEditBody } from './types/RequestEditBody';
import type { RequestEditView } from './types/RequestEditView';
import type { EditPointBody } from './types/EditPointBody';
import type { AgentReviewView } from './types/AgentReviewView';
import type { AnswerTeamBody } from './types/AnswerTeamBody';
import type { AccountRow } from './types/AccountRow';
import type { ChooseForAgentBody } from './types/ChooseForAgentBody';
import type { DecideRemarksBody } from './types/DecideRemarksBody';
import type { RemarkCodeView } from './types/RemarkCodeView';
import type { Said } from './types/Said';
import type { SettleVersionsBody } from './types/SettleVersionsBody';
import type { StartReviewBody } from './types/StartReviewBody';
import type { StopReviewBody } from './types/StopReviewBody';
import type { TeamPageView } from './types/TeamPageView';
import type { VersionsPageView } from './types/VersionsPageView';
import type { ActPointBody } from './types/ActPointBody';
import type { AgentPageView } from './types/AgentPageView';
import type { AgentPlace } from './types/AgentPlace';
import type { AnswerBody } from './types/AnswerBody';
import type { BoardView } from './types/BoardView';
import type { BranchesView } from './types/BranchesView';
import type { ChatRow } from './types/ChatRow';
import type { ChatView } from './types/ChatView';
import type { CompareView } from './types/CompareView';
import type { ControlBody } from './types/ControlBody';
import type { Created } from './types/Created';
import type { DeletedView } from './types/DeletedView';
import type { DeleteTaskBody } from './types/DeleteTaskBody';
import type { DeletionView } from './types/DeletionView';
import type { DiffView } from './types/DiffView';
import type { DocumentView } from './types/DocumentView';
import type { ExplainedView } from './types/ExplainedView';
import type { MadeView } from './types/MadeView';
import type { LeaveBody } from './types/LeaveBody';
import type { LeftView } from './types/LeftView';
import type { MessageBody } from './types/MessageBody';
import type { NewAgentBody } from './types/NewAgentBody';
import type { NewAgentView } from './types/NewAgentView';
import type { NewChatBody } from './types/NewChatBody';
import type { NewTaskBody } from './types/NewTaskBody';
import type { NewTaskChoices } from './types/NewTaskChoices';
import type { JudgePointBody } from './types/JudgePointBody';
import type { NewPointBody } from './types/NewPointBody';
import type { PairBody } from './types/PairBody';
import type { Paired } from './types/Paired';
import type { CloseBody } from './types/CloseBody';
import type { PinBody } from './types/PinBody';
import type { SnoozeBody } from './types/SnoozeBody';
import type { MemoryPage } from './types/MemoryPage';
import type { PlannedPage } from './types/PlannedPage';
import type { ProjectChangeBody } from './types/ProjectChangeBody';
import type { ProjectChanged } from './types/ProjectChanged';
import type { ProjectPage } from './types/ProjectPage';
import type { ProjectRow } from './types/ProjectRow';
import type { PullsPage } from './types/PullsPage';
import type { PlanBody } from './types/PlanBody';
import type { PlanView } from './types/PlanView';
import type { WaitsBody } from './types/WaitsBody';
import type { PointBandAnswer } from './types/PointBandAnswer';
import type { PointDoneView } from './types/PointDoneView';
import type { PointPageView } from './types/PointPageView';
import type { PointsMovedView } from './types/PointsMovedView';
import type { PointsToTaskBody } from './types/PointsToTaskBody';
import type { PointsView } from './types/PointsView';
import type { PointUndoCall } from './types/PointUndoCall';
import type { SendPointsBody } from './types/SendPointsBody';
import type { TriesView } from './types/TriesView';
import type { TryAnswerBody } from './types/TryAnswerBody';
import type { TryRowView } from './types/TryRowView';
import type { TryToldView } from './types/TryToldView';
import type { ToCheckView } from './types/ToCheckView';
import type { AnswersBody } from './types/AnswersBody';
import type { ReactBody } from './types/ReactBody';
import type { ReactedView } from './types/ReactedView';
import type { RequestView } from './types/RequestView';
import type { RunnerChoice } from './types/RunnerChoice';
import type { SeenView } from './types/SeenView';
import type { Session } from './types/Session';
import type { StartBody } from './types/StartBody';
import type { StoryView } from './types/StoryView';
import type { RequestStepLink } from './types/RequestStepLink';
import type { RequestStepView } from './types/RequestStepView';
import type { ReviewEntryView } from './types/ReviewEntryView';
import type { TaskView } from './types/TaskView';
import type { ThreadView } from './types/ThreadView';
import type { UndoSeenBody } from './types/UndoSeenBody';

const enc = encodeURIComponent;
const pointsPath = (id: string) => `/api/tasks/${enc(id)}/points`;
const privatePath = (id: string, point: string) => `/api/tasks/${enc(id)}/private-points/${enc(point)}`;
const agentPath = (id: string, place: AgentPlace) => talkPath({ task: id, place });
const messagePath = (talk: Talk, message: string) => `${talkPath(talk)}/messages/${enc(message)}`;
const reviewPath = (id: string) => `/api/requests/${enc(id)}/review`;
const agentReviewPath = (id: string) => `/api/tasks/${enc(id)}/review`;
const teamPath = (id: string) => `/api/tasks/${enc(id)}/team`;
const versionsPath = (id: string, which: string) => `/api/tasks/${enc(id)}/versions/${enc(which)}`;
const projectPath = (id: string) => `/api/projects/${enc(id)}`;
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
  /** `project` null: all of them. */
  board: (project: string | null = null) => get<BoardView>(`/api/board${project === null ? '' : `?project=${enc(project)}`}`),
  /** Somebody looks at the page. */
  present: () => tell('/api/visit/present'),
  seen: () => post<SeenView>('/api/visit/seen'),
  undoSeen: (mark: string) => post('/api/visit/undo', { mark } satisfies UndoSeenBody),
  /** The concierge writes it: it takes its time. */
  story: () => post<StoryView>('/api/story'),
  hideAlert: (id: string) => post(`/api/alerts/${enc(id)}/hide`),
  request: (id: string) => get<RequestView>(`/api/requests/${enc(id)}`),
  requestDiff: (id: string) => get<DiffView>(`/api/requests/${enc(id)}/diff`),
  review: (id: string) => get<GuidedView>(reviewPath(id)),
  /** The changes of one request (its point) or of one part of the rest. */
  reviewDiff: (id: string, what: string) => get<DiffView>(`${reviewPath(id)}/diff/${enc(what)}`),
  reviewDraft: (id: string, body: GuidedDraftBody) => post<GuidedSaved>(`${reviewPath(id)}/draft`, body),
  reviewApprove: (id: string, body: GuidedApproveBody) => post<GuidedAnswer>(`${reviewPath(id)}/approve`, body),
  reviewCorrections: (id: string, body: GuidedCorrectionsBody) => post<GuidedAnswer>(`${reviewPath(id)}/corrections`, body),
  answer: (id: string, body: AnswerBody) => post(`/api/requests/${enc(id)}/answer`, body),
  task: (id: string) => get<TaskView>(`/api/tasks/${enc(id)}`),
  requestStep: (id: string, step: RequestStepLink) =>
    get<RequestStepView>(`/api/tasks/${enc(id)}/request-steps/${enc(step.execution)}/${enc(step.agent)}/${enc(step.seq)}`),
  summarySeen: (id: string, through: string) => tell(`/api/tasks/${enc(id)}/summary-seen/${enc(through)}`),
  taskOpened: (id: string) => tell(`/api/tasks/${enc(id)}/opened`),
  branches: (id: string) => get<BranchesView>(`/api/tasks/${enc(id)}/branches`),
  /** Merges, or opens a pull request: hooks and pushes take their time. */
  leave: (id: string, body: LeaveBody) => post<LeftView>(`/api/tasks/${enc(id)}/leave`, body),
  thread: (id: string) => get<ThreadView>(`/api/tasks/${enc(id)}/thread`),
  taskMessage: (id: string, body: MessageBody) => postOnce(`/api/tasks/${enc(id)}/messages`, body),
  agent: (id: string, place: AgentPlace, full = false, timing?: ReadTiming) => {
    const path = agentPath(id, place);
    if (!full) return get<AgentPageView>(path, timing);
    startFrom(`${path}?full=true`, path);
    return get<AgentPageView>(`${path}?full=true`, timing);
  },
  agentMessage: (id: string, place: AgentPlace, body: MessageBody) => postOnce(`${agentPath(id, place)}/messages`, body),
  renameAgent: (id: string, place: AgentPlace, name: string) => post(`${agentPath(id, place)}/name`, { name } satisfies NameBody),
  /** Its harness is asked for its models: it takes its time. */
  engine: (talk: Talk) => get<EngineView>(`${talkPath(talk)}/engine`),
  setEngine: (talk: Talk, body: EngineBody) => post(`${talkPath(talk)}/engine`, body),
  /** Stops what runs; the conversation stays. */
  stop: (talk: Talk) => post(`${talkPath(talk)}/stop`),
  /** The three below: a message its agent has not read yet. */
  editMessage: (talk: Talk, message: string, text: string) => post(`${messagePath(talk, message)}/edit`, { text } satisfies EditMessageBody),
  removeMessage: (talk: Talk, message: string) => post(`${messagePath(talk, message)}/remove`),
  sendNow: (talk: Talk, message: string) => post(`${messagePath(talk, message)}/now`),
  acceptProposal: (id: string) => post<Created>(`/api/proposals/${enc(id)}/accept`),
  dismissProposal: (id: string) => post(`/api/proposals/${enc(id)}/dismiss`),
  taskCredit: (id: string, body: CreditBody) => post(`/api/tasks/${enc(id)}/credit`, body),
  chatCredit: (id: string, body: CreditBody) => post(`/api/chats/${enc(id)}/credit`, body),
  requestEdit: (id: string) => get<RequestEditView>(`/api/tasks/${enc(id)}/request`),
  saveRequest: (id: string, body: RequestEditBody) => post(`/api/tasks/${enc(id)}/request`, body),
  /** `version` null: the newest one. */
  document: (id: string, name: string, version: number | null) =>
    get<DocumentView>(`${documentPath(id, name)}${version === null ? '' : `/versions/${version}`}`),
  /** Somebody read this version. */
  documentRead: (id: string, name: string, version: number) => tell(`${documentPath(id, name)}/read/${version}`),
  compare: (id: string, name: string, from: number) => get<CompareView>(`${documentPath(id, name)}/compare/${from}`),
  explain: (id: string, name: string, from: number) => post<ExplainedView>(`${documentPath(id, name)}/explain/${from}`),
  /** In one message, with those no agent had yet. */
  sendAnswers: (id: string, body: AnswersBody) => post(`/api/tasks/${enc(id)}/answers`, body),
  react: (id: string, name: string, body: ReactBody) => post<ReactedView>(`${documentPath(id, name)}/react`, body),
  undoReaction: (id: string, made: MadeView) => post(`/api/tasks/${enc(id)}/reactions/undo`, made),
  tries: () => get<TriesView>('/api/tries'),
  answerTry: ({ task, document, id }: TryRowView, body: TryAnswerBody) =>
    post<TryToldView>(`${documentPath(task, document)}/tries/${enc(id)}/answer`, body),
  toCheck: () => get<ToCheckView>('/api/points'),
  points: (id: string) => get<PointsView>(pointsPath(id)),
  point: (id: string, point: number) => get<PointPageView>(`${pointsPath(id)}/${point}`),
  privatePoint: (id: string, point: string) => get<PointPageView>(privatePath(id, point)),
  /** Only the words of a selection: a read, sent as a POST for its list. */
  pointBand: (id: string, ids: number[]) => ask<PointBandAnswer>(`${pointsPath(id)}/band`, { ids }),
  notePoint: (id: string, body: NewPointBody) => post<PointDoneView>(pointsPath(id), body),
  judgePoint: (id: string, point: number, body: JudgePointBody) => post<PointDoneView>(`${pointsPath(id)}/${point}/judge`, body),
  actPoint: (id: string, point: number, body: ActPointBody) => post<PointDoneView>(`${pointsPath(id)}/${point}/act`, body),
  editPoint: (id: string, point: number, body: EditPointBody) => post(`${pointsPath(id)}/${point}/edit`, body),
  editPrivatePoint: (id: string, point: string, body: EditPointBody) => post(`${privatePath(id, point)}/edit`, body),
  sharePoint: (id: string, point: string, key: string) => post<PointDoneView>(`${privatePath(id, point)}/share`, { key }),
  deletePrivatePoint: (id: string, point: string) => post(`${privatePath(id, point)}/delete`),
  deletePrivatePointOnLeave: (id: string, point: string) => tell(`${privatePath(id, point)}/delete`),
  undoPoint: (id: string, call: PointUndoCall) => post(`${pointsPath(id)}/undo`, call),
  sendPoints: (id: string, body: SendPointsBody) => post<PointDoneView>(`${pointsPath(id)}/send`, body),
  pointsToTask: (id: string, body: PointsToTaskBody) => post<PointsMovedView>(`${pointsPath(id)}/task`, body),
  diff: (id: string) => get<DiffView>(`/api/tasks/${enc(id)}/diff`),
  control: (id: string, body: ControlBody) => post(`/api/tasks/${enc(id)}/control`, body),
  /** `hours` null: it comes back now. */
  snooze: (id: string, hours: number | null) => post(`/api/tasks/${enc(id)}/snooze`, { hours } satisfies SnoozeBody),
  pin: (id: string, on: boolean) => post(`/api/tasks/${enc(id)}/pin`, { on } satisfies PinBody),
  reopen: (id: string) => post(`/api/tasks/${enc(id)}/reopen`),
  /** One task of "Close all", which the human said yes to. */
  close: (id: string) => post(`/api/tasks/${enc(id)}/close`, { confirmed: true } satisfies CloseBody),
  /** What would be lost; git looks for it. */
  deletion: (id: string) => get<DeletionView>(`/api/tasks/${enc(id)}/deletion`),
  deleteTask: (id: string, body: DeleteTaskBody) => post<DeletedView>(`/api/tasks/${enc(id)}/delete`, body),
  /** The review by an agent. The one of the human is `review`, by its request. */
  agentReview: (id: string) => get<AgentReviewView>(agentReviewPath(id)),
  /** Slow when the task touches many repositories: read apart from the task. */
  reviewEntry: (id: string) => get<ReviewEntryView | null>(`${agentReviewPath(id)}/entry`),
  startReview: (id: string, body: StartReviewBody) => post(agentReviewPath(id), body),
  stopReview: (id: string, body: StopReviewBody) => post(`${agentReviewPath(id)}/stop`, body),
  decideRemarks: (id: string, body: DecideRemarksBody) => post<Said>(`${agentReviewPath(id)}/remarks`, body),
  remarkCode: (id: string, remark: string) => get<RemarkCodeView>(`${agentReviewPath(id)}/code/${enc(remark)}`),
  /** `of` null: the offer, or the last team; else the team of the run that request or file comes from. */
  team: (id: string, of: string | null) => get<TeamPageView>(of === null ? teamPath(id) : `${teamPath(id)}/requests/${enc(of)}`),
  answerTeam: (id: string, body: AnswerTeamBody) => post(teamPath(id), body),
  chooseForAgent: (id: string, agent: string, body: ChooseForAgentBody) => post(`${teamPath(id)}/agents/${enc(agent)}`, body),
  versions: (id: string, which: string) => get<VersionsPageView>(versionsPath(id, which)),
  settleVersions: (id: string, which: string, body: SettleVersionsBody) => post(versionsPath(id, which), body),
  newTaskChoices: () => get<NewTaskChoices>('/api/new-task'),
  createTask: (body: NewTaskBody) => post<Created>('/api/tasks', body),
  taskRunners: (id: string) => get<RunnerChoice[]>(`/api/tasks/${enc(id)}/runners`),
  noteDraft: (id: string, batch: string) => get<NoteDraftView>(`/api/tasks/${enc(id)}/logbook/${enc(batch)}`),
  writeNote: (id: string, batch: string, body: NoteBody) => post(`/api/tasks/${enc(id)}/logbook/${enc(batch)}`, body),
  redoNote: (id: string, batch: string, erase: boolean) => post(`/api/tasks/${enc(id)}/logbook/${enc(batch)}/redo`, { erase }),
  push: () => get<PushState>('/api/push'),
  pushKey: () => post<PushKey>('/api/push/key'),
  pushOn: (endpoint: string) => post('/api/push/on', { endpoint }),
  pushOff: () => post('/api/push/off'),
  ticketAccounts: () => get<TicketAccountView[]>('/api/tickets'),
  tickets: (body: TicketSearchBody) => ask<TicketsFound>('/api/tickets/search', body, patience.site),
  importTicket: (body: TicketImportBody) => ask<ImportedTicket>('/api/tickets/import', body, patience.site),
  plan: (id: string) => get<PlanView>(`/api/tasks/${enc(id)}/plan`),
  setPlan: (id: string, body: PlanBody) => post(`/api/tasks/${enc(id)}/plan`, body),
  unplan: (id: string) => post(`/api/tasks/${enc(id)}/unplan`),
  waits: (id: string, body: WaitsBody) => post(`/api/tasks/${enc(id)}/waits`, body),
  startTask: (id: string, body: StartBody) => post(`/api/tasks/${enc(id)}/start`, body),
  addAgent: (id: string, body: NewAgentBody) => post<NewAgentView>(`/api/tasks/${enc(id)}/agents`, body),
  accounts: () => get<AccountRow[]>('/api/accounts'),
  projects: () => get<ProjectRow[]>('/api/projects'),
  project: (id: string) => get<ProjectPage>(projectPath(id)),
  projectChats: (id: string) => get<ChatRow[]>(`${projectPath(id)}/chats`),
  projectMemory: (id: string) => get<MemoryPage>(`${projectPath(id)}/memory`),
  projectPulls: (id: string) => get<PullsPage>(`${projectPath(id)}/pulls`),
  projectPlanned: (id: string) => get<PlannedPage>(`${projectPath(id)}/planned`),
  changeProject: (id: string, body: ProjectChangeBody) => post<ProjectChanged>(`${projectPath(id)}/change`, body),
  createChat: (body: NewChatBody) => post<Created>('/api/chats', body),
  /** From its block number `from`; null: the last ones. `known`: what was asked before. */
  chat: (id: string, from: number | null = null, known: number | null = null) => {
    const path = (at: number | null) => `/api/chats/${enc(id)}${at === null ? '' : `?from=${at}`}`;
    if (from !== known) startFrom(path(from), path(known));
    return get<ChatView & { start: number }>(path(from));
  },
  chatMessage: (id: string, body: MessageBody) => postOnce(`/api/chats/${enc(id)}/messages`, body),
  chatAnswer: (id: string, request: string, body: AnswerBody) =>
    post(`/api/chats/${enc(id)}/requests/${enc(request)}/answer`, body),
  /** The same agent, with nothing said. */
  chatAfresh: (id: string) => post<Created>(`/api/chats/${enc(id)}/afresh`),
  /** The human said yes. */
  deleteChat: (id: string) => post(`/api/chats/${enc(id)}/delete`, { confirmed: true } satisfies CloseBody),
};
