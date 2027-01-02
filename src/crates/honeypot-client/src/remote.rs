//! What the gateway of the phones needs on top of [`ServiceClient`]: answers that carry the name
//! of their phone, who answered a request, what an answer or a start sets off, and the chats at a
//! glance.

use std::collections::BTreeMap;

use honeypot_core::answered::{AnswerEffects, AnsweredRequest, DeviceRef, LaunchEffects};
use honeypot_core::models::HarnessModels;
use honeypot_core::{ChatId, ExecutionId, ProjectId, RequestId, TaskId};
use jiff::Timestamp;
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};

use super::http::{HttpClient, segment};
use super::{
    AnswerRequest, ChatSummary, ClientError, ClientResult, ExecutionView, ImageAttachment,
    LaunchOptions, OutgoingMessage, ServiceClient, api,
};
use crate::board::DocumentDetail;
use crate::board::Written;
use crate::results::{QuestionReply, SendAnswers};

/// A chat in a list, with what its session does.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatActivity {
    pub summary: ChatSummary,
    pub busy: bool,
    /// Its agent waits for a permission.
    pub waiting: bool,
}

/// A client that can speak for a paired phone.
pub trait RemoteClient: ServiceClient {
    /// [`ServiceClient::answer`], recorded as the answer of `device`.
    fn answer_from(
        &self,
        device: &DeviceRef,
        request: &RequestId,
        answer: AnswerRequest,
        images: Vec<ImageAttachment>,
    ) -> ClientResult<()>;

    /// The models a harness offers on the machine of the service, spelled as in the agent files. The
    /// harness is started for it: it may take seconds.
    fn harness_models(&self, harness: &str) -> ClientResult<HarnessModels>;

    /// [`ServiceClient::answer_chat`], recorded as the answer of `device`.
    fn answer_chat_from(
        &self,
        device: &DeviceRef,
        chat: &ChatId,
        request: &RequestId,
        allow: bool,
    ) -> ClientResult<()>;

    /// [`crate::results::ResultsClient::answer_question_seen`], recorded as the answer of `device`
    /// when an agent asks the same in the conversation.
    fn answer_question_from(
        &self,
        device: &DeviceRef,
        task: &TaskId,
        document: &str,
        asked: (&str, Option<&str>),
        reply: &QuestionReply,
    ) -> ClientResult<DocumentDetail>;

    /// Several answers at once, in one message, with those no agent could take before. The agent
    /// that asks takes its conversation up again when nobody works: it may take minutes.
    fn send_answers_from(
        &self,
        device: &DeviceRef,
        task: &TaskId,
        send: &SendAnswers,
    ) -> ClientResult<()>;

    /// Who answered a request, and when. `NotFound`: nobody did, or it never existed.
    fn answered(&self, request: &RequestId) -> ClientResult<AnsweredRequest>;

    /// What an answer to this open request sets off.
    fn answer_effects(
        &self,
        execution: &ExecutionId,
        request: &RequestId,
    ) -> ClientResult<AnswerEffects>;

    /// What each recipe of a project, and each of its agents alone (`agent:<name>`), sends outside
    /// before it asks the human for the first time. One that cannot be read is absent.
    /// It is what a task of this project alone would start.
    fn launch_effects(&self, project: &ProjectId) -> ClientResult<BTreeMap<String, LaunchEffects>>;

    /// [`Self::launch_effects`] of what this task would start: with its main project, and the
    /// repositories of the others.
    fn task_launch_effects(&self, task: &TaskId) -> ClientResult<BTreeMap<String, LaunchEffects>>;

    /// The folders of the PC a phone must not read about: the data of HoneyPot (worktrees and
    /// documents included), its configuration, the projects, and the home of the person.
    fn pc_folders(&self) -> ClientResult<Vec<String>>;

    /// [`ServiceClient::start_execution`], of what the human was shown: another
    /// [`LaunchEffects::revision`] now, and it is refused (`recipe_changed`).
    fn start_shown(
        &self,
        task: &TaskId,
        options: LaunchOptions,
        revision: &str,
    ) -> ClientResult<ExecutionId>;

    /// [`BoardClient::write_to_task`](crate::board::BoardClient::write_to_task) to whoever the
    /// task talks to, recorded as the message of `device`.
    fn write_to_task_from(
        &self,
        device: &DeviceRef,
        task: &TaskId,
        message: OutgoingMessage,
    ) -> ClientResult<Written>;

    /// [`ServiceClient::execution_record`], under the name the phones use.
    fn run(&self, task: &TaskId) -> ClientResult<Option<ExecutionView>> {
        self.execution_record(task)
    }

    fn chats_waiting(&self) -> ClientResult<usize> {
        Ok(self
            .projects()?
            .iter()
            .filter_map(|p| self.chat_activity(&p.id).ok())
            .flatten()
            .filter(|chat| chat.waiting)
            .count())
    }

    /// The chats of a project, latest first.
    fn chat_activity(&self, project: &ProjectId) -> ClientResult<Vec<ChatActivity>> {
        self.chats(project)?
            .into_iter()
            .map(|summary| {
                let live = self.chat(&summary.id)?;
                let waiting = live.live.is_some() && !live.waiting.is_empty();
                Ok(ChatActivity {
                    busy: live.live.is_some_and(|session| session.busy),
                    waiting,
                    summary,
                })
            })
            .collect()
    }
}

pub(crate) fn signed(mut body: Value, device: &DeviceRef) -> Value {
    body["device"] = json!(device);
    body
}

#[derive(Deserialize)]
struct ApiChatActivity {
    #[serde(flatten)]
    chat: api::ApiChat,
    #[serde(default)]
    pending_permissions: usize,
}

impl RemoteClient for HttpClient {
    fn answer_question_from(
        &self,
        device: &DeviceRef,
        task: &TaskId,
        document: &str,
        asked: (&str, Option<&str>),
        reply: &QuestionReply,
    ) -> ClientResult<DocumentDetail> {
        self.answer_document(Some(device), task, document, asked, reply)
    }

    fn send_answers_from(
        &self,
        device: &DeviceRef,
        task: &TaskId,
        send: &SendAnswers,
    ) -> ClientResult<()> {
        self.send_answers(device, task, send)
    }

    fn answer_from(
        &self,
        device: &DeviceRef,
        request: &RequestId,
        answer: AnswerRequest,
        images: Vec<ImageAttachment>,
    ) -> ClientResult<()> {
        if let Some((path, body)) = api::proposal_call(request, &answer.answer) {
            self.send(Method::POST, &path, Some(&signed(body, device)))?;
            return Ok(());
        }
        let Some(mut body) = api::answer_body(&answer) else {
            return Err(ClientError::NotFound(request.to_string()));
        };
        if !images.is_empty() {
            body["images"] = api::message_body(&OutgoingMessage {
                text: String::new(),
                images,
                hold: false,
                id: None,
            })["images"]
                .take();
        }
        self.send(
            Method::POST,
            &format!("/inbox/{}/answer", segment(request.as_str())),
            Some(&signed(body, device)),
        )?;
        Ok(())
    }

    fn harness_models(&self, harness: &str) -> ClientResult<HarnessModels> {
        self.get(&format!("/harnesses/{}/models", segment(harness)))
    }

    fn answer_chat_from(
        &self,
        device: &DeviceRef,
        chat: &ChatId,
        request: &RequestId,
        allow: bool,
    ) -> ClientResult<()> {
        let decision = if allow { "allow_once" } else { "deny" };
        self.send(
            Method::POST,
            &format!(
                "/chats/{}/requests/{}/answer",
                segment(chat.as_str()),
                segment(request.as_str())
            ),
            Some(&signed(json!({ "decision": decision }), device)),
        )?;
        Ok(())
    }

    fn answered(&self, request: &RequestId) -> ClientResult<AnsweredRequest> {
        self.get(&format!("/requests/{}/answer", segment(request.as_str())))
    }

    fn answer_effects(
        &self,
        execution: &ExecutionId,
        request: &RequestId,
    ) -> ClientResult<AnswerEffects> {
        self.get(&format!(
            "/executions/{}/requests/{}/effects",
            segment(execution.as_str()),
            segment(request.as_str())
        ))
    }

    fn launch_effects(&self, project: &ProjectId) -> ClientResult<BTreeMap<String, LaunchEffects>> {
        self.get(&format!(
            "/projects/{}/launch-effects",
            segment(project.as_str())
        ))
    }

    fn task_launch_effects(&self, task: &TaskId) -> ClientResult<BTreeMap<String, LaunchEffects>> {
        self.get(&format!("/tasks/{}/launch-effects", segment(task.as_str())))
    }

    fn pc_folders(&self) -> ClientResult<Vec<String>> {
        self.get("/folders")
    }

    fn start_shown(
        &self,
        task: &TaskId,
        options: LaunchOptions,
        revision: &str,
    ) -> ClientResult<ExecutionId> {
        self.start_in(task, &options, Some(revision))
    }

    fn write_to_task_from(
        &self,
        device: &DeviceRef,
        task: &TaskId,
        message: OutgoingMessage,
    ) -> ClientResult<Written> {
        self.write_message(task, &signed(api::message_body(&message), device))
    }

    fn chats_waiting(&self) -> ClientResult<usize> {
        self.get("/chat-count/waiting")
    }

    fn chat_activity(&self, project: &ProjectId) -> ClientResult<Vec<ChatActivity>> {
        let chats: Vec<ApiChatActivity> =
            self.get(&format!("/projects/{}/chats", segment(project.as_str())))?;
        let now = Timestamp::now();
        Ok(chats
            .iter()
            .map(|c| ChatActivity {
                summary: api::chat_summary(&c.chat, now),
                busy: c.chat.live.as_ref().is_some_and(|live| live.busy),
                waiting: c.chat.live.is_some() && c.pending_permissions > 0,
            })
            .collect())
    }
}
