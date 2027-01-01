//! The service, as one call of one phone sees it: a closed list of what the screens read, and of
//! what they change. A change asks once more, right before it leaves, whether the phone is still
//! welcome and its door still open: what was read before it may have taken long. The client itself
//! is out of reach, so that no change can forget to ask.

use std::cell::Cell;
use std::collections::BTreeMap;

use honeypot_client::board::{
    BoardTask, DeletionPreview, DeletionReport, DocumentDetail, DocumentSummary, NewTask,
    RunAgents, TaskChange, TaskThread, Written,
};
use honeypot_client::concierge::ConciergeView;
use honeypot_client::logbook::{Logbook, WhatHappened};
use honeypot_client::points::{DraftSaved, Judgement, NewPoint, PointEdit, PointsRoute};
use honeypot_client::project_sheet::{SheetChange, SheetChanged};
use honeypot_client::results::{
    DocumentVersion, Made, QuestionReply, Reacted, Reaction, TaskQuestion, TaskResult,
};
use honeypot_client::tries::{AnswerTry, OpenTry, TryAnswered};
use honeypot_client::{
    AgentDetail, AgentSession, AgentTranscript, AnswerRequest, AttachmentSource, ChatActivity,
    ChatDetail, ChatSummary, ClientError, ClientResult, ControlAction, ConversationRef, Counters,
    Decided, Decision, DiffData, ExecutionView, LaunchOptions, LaunchPreview, LaunchQuestion,
    Links, MessageDelivery, NewChat, OutgoingMessage, ProjectSummary, ReleasedLine, RemarkAction,
    RemarksDecided, RemoteClient, ReviewAtLaunch, ReviewCode, ReviewDecision, ReviewOffer,
    ReviewStart, ReviewView, TaskAttachment, TaskCard, TaskFields, TaskPlace, TeamAnswer,
    UploadedAttachment, WhichVersions,
};
use honeypot_client::{BeforeLeaving, MergeOutcome, Proposal};
use honeypot_core::accounts::AccountsView;
use honeypot_core::agent_review::AgentReview;
use honeypot_core::answered::{AnswerEffects, AnsweredRequest, DeviceRef, LaunchEffects};
use honeypot_core::batch::{BatchId, BatchNote};
use honeypot_core::document::AgentRef;
use honeypot_core::models::HarnessModels;
use honeypot_core::project_memory::ProjectMemory;
use honeypot_core::project_overview::ProjectOverview;
use honeypot_core::projection::{BatchEntry, PointView, ResultTarget};
use honeypot_core::pull_request::ProjectPulls;
use honeypot_core::repeat::ProjectRepeats;
use honeypot_core::review_guide::{RequestCode, ReviewGuide};
use honeypot_core::team_view::{MarkedFile, TeamProposal, TeamView, VersionAction, VersionsView};
use honeypot_core::{
    ChatId, ExecutionId, PointPlace, PointPromise, PrivatePoint, ProjectId, ProjectTree, RequestId,
    ReviewDraft, TaskId, TeamChoice, Ticket, TicketAccount, TicketLine, Visit,
};
use honeypot_core::{SessionSettings, SettingsChange};
use jiff::Timestamp;

/// The code of a phone that is not welcome, or no longer.
pub(crate) const NOT_PAIRED: &str = "not_paired";

pub(crate) struct Pc<'a> {
    client: &'a dyn RemoteClient,
    /// May this phone still change something?
    may_write: &'a dyn Fn() -> ClientResult<()>,
    /// A change left for the service.
    wrote: Cell<bool>,
    pub reads: Cell<usize>,
    /// The service did one.
    changed: Cell<bool>,
    pub device: DeviceRef,
    pub now: Timestamp,
}

impl<'a> Pc<'a> {
    pub fn new(
        client: &'a dyn RemoteClient,
        may_write: &'a dyn Fn() -> ClientResult<()>,
        device: DeviceRef,
    ) -> Self {
        Self {
            client,
            may_write,
            wrote: Cell::new(false),
            reads: Cell::new(0),
            changed: Cell::new(false),
            device,
            now: Timestamp::now(),
        }
    }

    /// `false`: whatever went wrong, nothing was done.
    pub fn wrote(&self) -> bool {
        self.wrote.get()
    }

    /// `true`: whatever went wrong afterwards, something was done.
    pub fn changed(&self) -> bool {
        self.changed.get()
    }
}

/// The refusal of a phone revoked meanwhile.
pub(crate) fn no_longer_paired() -> ClientError {
    ClientError::Api {
        code: NOT_PAIRED.into(),
        message: "this phone is no longer paired".into(),
    }
}

macro_rules! reads {
    ($(fn $name:ident($($arg:ident: $of:ty),*) -> $gives:ty;)*) => {
        impl Pc<'_> {
            $(pub fn $name(&self, $($arg: $of),*) -> ClientResult<$gives> {
                self.reads.set(self.reads.get() + 1);
                self.client.$name($($arg),*)
            })*
        }
    };
}

macro_rules! writes {
    ($(fn $name:ident($($arg:ident: $of:ty),*) -> $gives:ty;)*) => {
        impl Pc<'_> {
            $(pub fn $name(&self, $($arg: $of),*) -> ClientResult<$gives> {
                (self.may_write)()?;
                self.wrote.set(true);
                let done = self.client.$name($($arg),*)?;
                self.changed.set(true);
                Ok(done)
            })*
        }
    };
}

// Only what changes nothing on the PC.
reads! {
    fn accounts() -> AccountsView;
    fn agents(project: Option<&ProjectId>) -> Vec<AgentDetail>;
    fn answer_effects(execution: &ExecutionId, request: &RequestId) -> AnswerEffects;
    fn answered(request: &RequestId) -> AnsweredRequest;
    fn attachment(source: &AttachmentSource, file: &str) -> Vec<u8>;
    fn board() -> Vec<BoardTask>;
    fn board_task(task: &TaskId) -> BoardTask;
    fn chat(chat: &ChatId) -> ChatDetail;
    fn chats_waiting() -> usize;
    fn chat_activity(project: &ProjectId) -> Vec<ChatActivity>;
    fn chats(project: &ProjectId) -> Vec<ChatSummary>;
    fn concierge() -> Option<ConciergeView>;
    fn counters() -> Counters;
    fn deletion_preview(task: &TaskId) -> DeletionPreview;
    fn diff(execution: &ExecutionId) -> DiffData;
    fn document(task: &TaskId, name: &str) -> DocumentDetail;
    fn document_at(task: &TaskId, name: &str, version: u32) -> DocumentDetail;
    fn document_versions(task: &TaskId, name: &str) -> Vec<DocumentVersion>;
    fn documents(task: &TaskId) -> Vec<DocumentSummary>;
    fn harness_models(harness: &str) -> HarnessModels;
    fn inbox() -> Vec<Decision>;
    fn kanban() -> Vec<TaskCard>;
    fn launch_effects(project: &ProjectId) -> BTreeMap<String, LaunchEffects>;
    fn launch_preview(question: &LaunchQuestion) -> LaunchPreview;
    fn logbook(task: &TaskId) -> Logbook;
    fn places(task: &TaskId) -> Vec<TaskPlace>;
    fn points_route(task: &TaskId) -> Option<PointsRoute>;
    fn private_points(task: &TaskId) -> Vec<PrivatePoint>;
    fn project_memory(project: &ProjectId) -> ProjectMemory;
    fn project_overview(project: &ProjectId) -> ProjectOverview;
    fn project_pulls(project: &ProjectId) -> ProjectPulls;
    fn project_repeats(project: &ProjectId) -> ProjectRepeats;
    fn project_tree() -> ProjectTree;
    fn tries() -> Vec<OpenTry>;
    fn projects() -> Vec<ProjectSummary>;
    fn result(target: &ResultTarget) -> TaskResult;
    fn review(task: &TaskId) -> ReviewView;
    fn review_code(execution: &ExecutionId) -> ReviewCode;
    fn review_draft(task: &TaskId) -> ReviewDraft;
    fn review_guide(execution: &ExecutionId, request: Option<&RequestId>) -> ReviewGuide;
    fn request_diff(execution: &ExecutionId, code: &RequestCode) -> DiffData;
    fn review_at_launch(project: &ProjectId) -> Option<ReviewAtLaunch>;
    fn review_offer(task: &TaskId) -> Option<ReviewOffer>;
    fn run(task: &TaskId) -> Option<ExecutionView>;
    fn sessions(execution: &ExecutionId) -> Vec<AgentSession>;
    fn task_agents(task: &TaskId) -> Vec<RunAgents>;
    fn task_attachments(project: &ProjectId, task: &TaskId) -> Vec<TaskAttachment>;
    fn task_questions(task: &TaskId) -> Vec<TaskQuestion>;
    fn task_fields(task: &TaskId) -> TaskFields;
    fn task_launch_effects(task: &TaskId) -> BTreeMap<String, LaunchEffects>;
    fn team(task: &TaskId, execution: Option<&ExecutionId>) -> Option<TeamView>;
    fn team_proposal(task: &TaskId) -> Option<TeamProposal>;
    fn thread(task: &TaskId) -> TaskThread;
    fn request_step(task: &TaskId, agent: &AgentRef, seq: u64) -> Vec<honeypot_core::projection::requests::Evidence>;
    fn recent_transcript(execution: &ExecutionId, agent: &str, limit: usize) -> AgentTranscript;
    fn ticket(link: &str) -> Ticket;
    fn ticket_accounts() -> Option<Vec<TicketAccount>>;
    fn tickets(account: &str, words: &str) -> Vec<TicketLine>;
    fn transcript(execution: &ExecutionId, agent: &str) -> AgentTranscript;
    fn versions(task: &TaskId, which: &WhichVersions) -> VersionsView;
    fn visit() -> Option<Visit>;
}

// Everything else, and what has the concierge write: it costs.
writes! {
    fn answer_try(task: &TaskId, document: &str, id: &str, answer: &AnswerTry) -> TryAnswered;
    fn accept_proposal(proposal: &RequestId) -> TaskId;
    fn add_dependency(task: &TaskId, on: &TaskId) -> ();
    fn add_private_point(task: &TaskId, text: &str, place: Option<&PointPlace>) -> PrivatePoint;
    fn add_task(new: NewTask) -> TaskId;
    fn answer_chat_from(device: &DeviceRef, chat: &ChatId, request: &RequestId, allow: bool) -> ();
    fn answer_question_from(
        device: &DeviceRef, task: &TaskId, document: &str, asked: (&str, Option<&str>),
        reply: &QuestionReply
    ) -> DocumentDetail;
    fn send_answers_from(device: &DeviceRef, task: &TaskId, send: &honeypot_client::results::SendAnswers) -> ();
    fn answer_team(task: &TaskId, answer: &TeamAnswer) -> ExecutionId;
    fn answer_from(device: &DeviceRef, request: &RequestId, answer: AnswerRequest, images: Vec<honeypot_client::ImageAttachment>) -> ();
    fn approve_review_from(
        device: &DeviceRef, request: &RequestId, decision: &ReviewDecision
    ) -> Decided;
    fn ask_corrections_from(
        device: &DeviceRef, task: &TaskId, request: &RequestId, points: Option<&[u64]>,
        decision: &ReviewDecision
    ) -> ();
    fn save_review_draft(task: &TaskId, draft: &ReviewDraft) -> DraftSaved;
    fn cancel_execution(execution: &ExecutionId) -> ();
    fn close_task(project: &ProjectId, task: &TaskId) -> Vec<ReleasedLine>;
    fn change_settings(
        conversation: &ConversationRef, change: &SettingsChange
    ) -> SessionSettings;
    fn change_sheet(project: &ProjectId, change: SheetChange) -> SheetChanged;
    fn change_task(task: &TaskId, change: TaskChange) -> ();
    fn choose_for_agent_from(
        device: &DeviceRef, task: &TaskId, of: (&ExecutionId, &str), request: &RequestId,
        choice: TeamChoice
    ) -> ();
    fn control(execution: &ExecutionId, action: ControlAction) -> ();
    fn create_chat(project: &ProjectId, options: NewChat) -> ChatId;
    fn decide_remarks(
        task: &TaskId,
        review: &ExecutionId,
        remarks: &[u32],
        action: &RemarkAction
    ) -> RemarksDecided;
    fn delete_chat(chat: &ChatId) -> ();
    fn delete_point(task: &TaskId, id: u64) -> ();
    fn delete_task(task: &TaskId, token: &str) -> DeletionReport;
    fn delete_private_point(task: &TaskId, id: &str) -> ();
    fn delete_task_attachment(project: &ProjectId, task: &TaskId, file: &str) -> ();
    fn dismiss_alert(alert: &RequestId) -> ();
    fn drop_point(task: &TaskId, id: u64, why: Option<&str>) -> ();
    fn edit_message(conversation: &ConversationRef, message: &str, text: &str) -> ();
    fn edit_point(task: &TaskId, id: u64, edit: &PointEdit) -> PointView;
    fn edit_private_point(
        task: &TaskId, id: &str, text: &str, place: Option<&PointPlace>
    ) -> PrivatePoint;
    fn explain_versions(task: &TaskId, document: &str, from: u32, to: u32) -> Option<String>;
    fn judge_point(task: &TaskId, id: u64, says: &Judgement) -> PointView;
    fn merge_place(task: &TaskId, place: &str, before: &BeforeLeaving) -> MergeOutcome;
    fn mark_read(task: &TaskId, name: &str, version: u32) -> ();
    fn link_task(task: &TaskId, links: Links) -> ();
    fn new_point(task: &TaskId, new: &NewPoint) -> PointView;
    fn points_to_task(task: &TaskId, ids: &[u64], title: Option<&str>) -> TaskId;
    fn pin_task(task: &TaskId, on: bool) -> ();
    fn present() -> ();
    fn promise_points(task: &TaskId, ids: &[u64], to: Option<PointPromise>) -> ();
    fn propose_place(task: &TaskId, place: &str, proposal: &Proposal) -> String;
    fn put_visit(mark: Timestamp) -> ();
    fn redo_note(task: &TaskId, batch: &BatchId, force: bool) -> BatchEntry;
    fn react(task: &TaskId, document: &str, reaction: &Reaction) -> Reacted;
    fn remove_dependency(task: &TaskId, on: &TaskId) -> ();
    fn remove_message(conversation: &ConversationRef, message: &str) -> ();
    fn rename_agent(agent: &AgentRef, name: &str) -> ();
    fn reopen_task(project: &ProjectId, task: &TaskId) -> ();
    fn restore_point(task: &TaskId, id: u64) -> PointView;
    fn retry_quota(quota: &str) -> ();
    fn schedule_task(task: &TaskId, at: &str, options: LaunchOptions) -> ();
    fn seen() -> Option<Timestamp>;
    fn send_chat(chat: &ChatId, message: OutgoingMessage) -> MessageDelivery;
    fn send_message(
        execution: &ExecutionId, agent: &str, message: OutgoingMessage
    ) -> MessageDelivery;
    fn send_message_now(conversation: &ConversationRef, message: &str) -> ();
    fn send_points(task: &TaskId, ids: &[u64], to: Option<&AgentRef>) -> PointsRoute;
    fn set_task_description(project: &ProjectId, task: &TaskId, description: &str) -> ();
    fn settle_versions_from(device: &DeviceRef, task: &TaskId, request: &RequestId, action: &VersionAction
    ) -> Option<MarkedFile>;
    fn share_private_point(task: &TaskId, id: &str, review: bool) -> PointView;
    fn snooze_task(task: &TaskId, hours: u32) -> ();
    fn start_agent_review(task: &TaskId, start: &ReviewStart) -> AgentReview;
    fn start_shown(task: &TaskId, options: LaunchOptions, revision: &str) -> ExecutionId;
    fn stop_agent_review(task: &TaskId, review: &ExecutionId) -> AgentReview;
    fn stop_chat(chat: &ChatId) -> ();
    fn stop_turn(conversation: &ConversationRef) -> ();
    fn switch_chat_account(chat: &ChatId, to: &str) -> ();
    fn switch_run_account(execution: &ExecutionId, to: &str) -> ();
    fn take_back_point(task: &TaskId, id: u64) -> ();
    fn summary_seen(task: &TaskId, mark: Timestamp) -> ();
    fn task_opened(task: &TaskId) -> ();
    fn undo_reaction(task: &TaskId, made: &Made) -> ();
    fn unschedule_task(task: &TaskId) -> ();
    fn unsnooze_task(task: &TaskId) -> ();
    fn upload_task_attachment(
        project: &ProjectId, task: &TaskId, name: &str, media_type: &str, bytes: Vec<u8>
    ) -> UploadedAttachment;
    fn what_happened(since: Option<Timestamp>) -> WhatHappened;
    fn write_to_task_from(device: &DeviceRef, task: &TaskId, message: OutgoingMessage) -> Written;
    fn write_note(task: &TaskId, batch: &BatchId, note: &BatchNote) -> BatchEntry;
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_client::board::BoardClient;
    use honeypot_client::mock::MockClient;

    use crate::dto::Created;
    use crate::refusal::Answer;

    /// The first bytes of a picture, enough to be taken for one.
    const PNG: &str = "iVBORw0KGgoAAAAA";

    fn device() -> DeviceRef {
        DeviceRef {
            id: "d".into(),
            name: "Phone".into(),
        }
    }

    fn new_task() -> NewTask {
        NewTask {
            title: "too late".into(),
            ..NewTask::default()
        }
    }

    fn message() -> OutgoingMessage {
        OutgoingMessage {
            text: "too late".into(),
            images: Vec::new(),
            hold: false,
            id: None,
        }
    }

    #[test]
    fn a_phone_revoked_between_what_it_reads_and_what_it_changes_changes_nothing() {
        let client = MockClient::new();
        let before = client.board().expect("board").len();
        let welcome = Cell::new(true);
        let may_write = || welcome.get().then_some(()).ok_or_else(no_longer_paired);
        let pc = Pc::new(&client, &may_write, device());
        assert_eq!(pc.board().expect("read").len(), before);
        // On the PC, meanwhile.
        welcome.set(false);
        assert_eq!(pc.add_task(new_task()), Err(no_longer_paired()));
        assert!(!pc.wrote());
        assert_eq!(client.board().expect("board").len(), before);

        welcome.set(true);
        pc.add_task(new_task()).expect("added");
        assert!(pc.wrote());
        assert_eq!(client.board().expect("board").len(), before + 1);
    }

    #[test]
    fn a_creation_that_breaks_off_is_not_told_as_a_warning() {
        use crate::dto::{NewChatBody, NewTaskBody};
        use crate::views::{chat, new_task};
        use serde_json::{from_value, json};

        type Create<'a> = dyn Fn(&Pc<'_>) -> Answer<Created> + 'a;

        let client = MockClient::new();
        let free = || Ok(());
        let known = new_task::choices(&Pc::new(&client, &free, device())).expect("choices");
        let project = known.projects.iter().find(|p| !p.runners.is_empty());
        let project = project.expect("a project");
        let runner = &project.runners[0];
        // One change leaves, then the next one meets `error`.
        let after_one = |error: ClientError, create: &Create| {
            let left = Cell::new(1);
            let may_write = || match left.replace(0) {
                0 => Err(error.clone()),
                _ => Ok(()),
            };
            create(&Pc::new(&client, &may_write, device()))
        };
        let picture = json!({ "name": "a.png", "media_type": "image/png", "data": PNG });
        let with_picture = |pc: &Pc<'_>| {
            let body = json!({ "key": "k", "text": "New", "images": [picture] });
            new_task::create(pc, from_value::<NewTaskBody>(body).expect("body"))
        };
        let started = |pc: &Pc<'_>| {
            let body = json!({
                "key": "k", "text": "New", "project": project.id,
                "start": runner.id, "revision": runner.revision, "confirmed": true,
            });
            new_task::create(pc, from_value::<NewTaskBody>(body).expect("body"))
        };
        let a_chat = |pc: &Pc<'_>| {
            let body = json!({ "project": project.id, "message": { "key": "k", "text": "Hi" } });
            chat::create(pc, from_value::<NewChatBody>(body).expect("body"))
        };
        let api = |code: &str| ClientError::Api {
            code: code.into(),
            message: "why".into(),
        };
        let creations: [&Create; 3] = [&with_picture, &started, &a_chat];
        for create in creations {
            for (error, code) in [
                (no_longer_paired(), NOT_PAIRED),
                (api("not_confirmed"), "not_confirmed"),
                (ClientError::Unavailable("closed".into()), "service_down"),
            ] {
                let refused = after_one(error, create).expect_err("told");
                assert_eq!(refused.code, code);
            }
            let created = after_one(api("too_many"), create).expect("created");
            assert!(created.warning.is_some(), "an ordinary failure");
        }
    }

    #[test]
    fn every_change_asks_first() {
        let client = MockClient::new();
        let asked = Cell::new(0);
        let may_write = || {
            asked.set(asked.get() + 1);
            Err(no_longer_paired())
        };
        let pc = Pc::new(&client, &may_write, device());
        let (project, task) = (ProjectId::from("p"), TaskId::from("t-vague"));
        let (execution, chat) = (ExecutionId::from("e"), ChatId::from("chat-quotas"));
        let request = RequestId::from("req-perm");
        let batch = BatchId::new(&execution, 1);
        let turn = ConversationRef::Chat(chat.clone());
        let reply = QuestionReply::Text("too late".into());
        let reaction = Reaction {
            kind: honeypot_client::results::ReactionKind::Note,
            version: 1,
            quote: "q".into(),
            text: None,
        };
        let no_team = TeamAnswer::default();
        let allow = || honeypot_client::Answer::Retry.into();
        let agent = AgentRef {
            execution: execution.clone(),
            agent: "dev-1".into(),
        };
        let refused = [
            pc.accept_proposal(&request).err(),
            pc.change_settings(&turn, &SettingsChange::default()).err(),
            pc.change_task(&task, TaskChange::default()).err(),
            pc.delete_chat(&chat).err(),
            pc.delete_task_attachment(&project, &task, "a.png").err(),
            pc.edit_message(&turn, "m", "x").err(),
            pc.remove_message(&turn, "m").err(),
            pc.rename_agent(&agent, "x").err(),
            pc.retry_quota("claude").err(),
            pc.send_message_now(&turn, "m").err(),
            pc.switch_chat_account(&chat, "claude/b").err(),
            pc.switch_run_account(&execution, "claude/b").err(),
            pc.add_task(new_task()).err(),
            pc.answer_chat_from(&pc.device, &chat, &request, true).err(),
            pc.answer_from(&pc.device, &request, allow(), Vec::new())
                .err(),
            pc.approve_review_from(&pc.device, &request, &ReviewDecision::default())
                .err(),
            pc.ask_corrections_from(
                &pc.device,
                &task,
                &request,
                None,
                &ReviewDecision::default(),
            )
            .err(),
            pc.save_review_draft(&task, &ReviewDraft::default()).err(),
            pc.answer_question_from(&pc.device, &task, "d", ("q", None), &reply)
                .err(),
            pc.send_answers_from(
                &pc.device,
                &task,
                &honeypot_client::results::SendAnswers {
                    answers: Vec::new(),
                },
            )
            .err(),
            pc.explain_versions(&task, "d", 1, 2).err(),
            pc.mark_read(&task, "d", 1).err(),
            pc.react(&task, "d", &reaction).err(),
            pc.undo_reaction(&task, &Made::Point { id: 1 }).err(),
            pc.what_happened(None).err(),
            pc.cancel_execution(&execution).err(),
            pc.close_task(&project, &task).err(),
            pc.control(&execution, ControlAction::Pause).err(),
            pc.create_chat(&project, NewChat::default()).err(),
            pc.dismiss_alert(&request).err(),
            pc.pin_task(&task, true).err(),
            pc.reopen_task(&project, &task).err(),
            pc.snooze_task(&task, 4).err(),
            pc.unsnooze_task(&task).err(),
            pc.change_sheet(&"honeypot".into(), SheetChange::RefreshPulls)
                .err(),
            pc.schedule_task(&task, "18:00", LaunchOptions::default())
                .err(),
            pc.unschedule_task(&task).err(),
            pc.write_note(&task, &batch, &BatchNote::default()).err(),
            pc.redo_note(&task, &batch, true).err(),
            pc.add_dependency(&task, &task).err(),
            pc.remove_dependency(&task, &task).err(),
            pc.present().err(),
            pc.put_visit(pc.now).err(),
            pc.seen().err(),
            pc.send_chat(&chat, message()).err(),
            pc.send_message(&execution, "dev-1", message()).err(),
            pc.set_task_description(&project, &task, "x").err(),
            pc.start_shown(&task, LaunchOptions::default(), "r").err(),
            pc.stop_chat(&chat).err(),
            pc.stop_turn(&turn).err(),
            pc.task_opened(&task).err(),
            pc.upload_task_attachment(&project, &task, "a.png", "image/png", Vec::new())
                .err(),
            pc.write_to_task_from(&pc.device, &task, message()).err(),
            pc.add_private_point(&task, "x", None).err(),
            pc.delete_point(&task, 1).err(),
            pc.delete_task(&task, "t").err(),
            pc.delete_private_point(&task, "private-1").err(),
            pc.drop_point(&task, 1, None).err(),
            pc.edit_point(&task, 1, &PointEdit::default()).err(),
            pc.edit_private_point(&task, "private-1", "x", None).err(),
            pc.judge_point(&task, 1, &Judgement::default()).err(),
            pc.new_point(&task, &NewPoint::default()).err(),
            pc.points_to_task(&task, &[1], None).err(),
            pc.promise_points(&task, &[1], None).err(),
            pc.restore_point(&task, 1).err(),
            pc.send_points(&task, &[1], None).err(),
            pc.share_private_point(&task, "private-1", false).err(),
            pc.take_back_point(&task, 1).err(),
            pc.answer_team(&task, &no_team).err(),
            pc.choose_for_agent_from(
                &pc.device,
                &task,
                (&execution, "a"),
                &request,
                TeamChoice::Restart,
            )
            .err(),
            pc.settle_versions_from(&pc.device, &task, &request, &VersionAction::Left)
                .err(),
            pc.merge_place(&task, "p", &BeforeLeaving::default()).err(),
            pc.propose_place(&task, "p", &Proposal::default()).err(),
            pc.start_agent_review(&task, &ReviewStart::default()).err(),
            pc.stop_agent_review(&task, &execution).err(),
            pc.decide_remarks(&task, &execution, &[1], &RemarkAction::Fix)
                .err(),
        ];
        assert_eq!(asked.get(), refused.len());
        for error in refused {
            assert_eq!(error, Some(no_longer_paired()));
        }
        assert!(!pc.wrote());
    }
}
