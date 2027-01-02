//! What the human writes is done once. The client gives its message an id, which the journal keeps
//! with what the message did ([`honeypot_core::sent`]): the same call again, at the same time or
//! after a restart, finds it there and gets the same answer.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

use honeypot_core::projection::TaskRecord;
use honeypot_core::sent::{is_message_id, pictures_ahead, sent_in_run};
use honeypot_core::{
    AgentRef, Attachment, ChatId, EventEnvelope, ExecutionEvent, ExecutionId, HumanAnswer,
    MessageDelivery, ProjectId, RequestId, TaskEvent, TaskId,
};
use honeypot_engine::chat::CHAT_AGENT;
use honeypot_engine::messages::{self, Sending};
use honeypot_harness::{ImageInput, UserMessage};

use super::afterword::write_to;
use crate::core::{Core, lock};
use crate::error::{ApiError, ApiResult};

type Turn = tokio::sync::Mutex<()>;

/// The ids at work now: two calls with the same one go one after the other.
#[derive(Default)]
pub(crate) struct Turns(Mutex<HashMap<String, Weak<Turn>>>);

impl Turns {
    fn of(&self, id: &str) -> Arc<Turn> {
        let mut turns = lock(&self.0);
        turns.retain(|_, turn| turn.strong_count() > 0);
        if let Some(turn) = turns.get(id).and_then(Weak::upgrade) {
            return turn;
        }
        let turn = Arc::default();
        turns.insert(id.to_owned(), Arc::downgrade(&turn));
        turn
    }
}

/// Runs `work` alone for `id`, to its end even when the client hangs up. `work` looks itself at
/// what the journal knows ([`Before`]). Without an id, it just runs.
pub(super) async fn once<T, W>(
    core: &Core,
    id: Option<String>,
    work: impl FnOnce(Option<String>) -> W,
) -> ApiResult<T>
where
    T: Send + 'static,
    W: Future<Output = ApiResult<T>> + Send + 'static,
{
    let Some(id) = id else {
        return work(None).await;
    };
    if !is_message_id(&id) {
        return Err(ApiError::invalid(
            "invalid_message_id",
            "a message id has 16 to 64 characters among a-z, 0-9 and -",
        ));
    }
    let turn = core.turns.of(&id);
    let work = work(Some(id));
    let done = tokio::spawn(async move {
        let _turn = turn.lock_owned().await;
        work.await
    });
    done.await.map_err(ApiError::internal)?
}

/// What a message with the same id already did.
#[derive(Debug, Default)]
pub(super) struct Before {
    /// Who got it. `None`: the concierge of the task, or the agent of a chat.
    pub to: Option<AgentRef>,
    /// The question it answered.
    pub answered: Option<RequestId>,
    pub delivery: MessageDelivery,
    pub attachments: Vec<Attachment>,
    /// Its pictures went ahead, then the service stopped: its text did nothing yet.
    pub only_pictures: bool,
    /// It is written, and its agent never had it.
    pub unread: bool,
    text: String,
    /// Its pictures went ahead, as a message of their own.
    ahead: bool,
    /// Where its pictures are.
    folder: PathBuf,
}

impl Before {
    /// In the journals of a task.
    pub fn of_task(
        core: &Core,
        task: &TaskId,
        record: &TaskRecord,
        id: &str,
    ) -> ApiResult<Option<Self>> {
        for run in record.executions.iter().rev() {
            if let Some(before) = Self::of_run(core, &run.execution, id)? {
                return Ok(Some(before));
            }
        }
        let runtime = core.task(task)?;
        if !runtime.read(|state| state.sent.contains(id)) {
            return Ok(None);
        }
        let events = honeypot_store::read_from::<TaskEvent>(runtime.folder.events(), 1)?;
        Ok(events.into_iter().find_map(|e| match e.event {
            TaskEvent::MessagePosted { id: of, text, .. } if of == id => Some(Self {
                text,
                ..Self::default()
            }),
            _ => None,
        }))
    }

    /// In the journal of a run. It is read only when the run knows the id.
    pub fn of_run(core: &Core, run: &ExecutionId, id: &str) -> ApiResult<Option<Self>> {
        let ahead = pictures_ahead(id);
        let known = core.read_exec(run, |s| s.sent.contains(id) || s.sent.contains(&ahead));
        let Some(exec) = core.exec_ref(run).filter(|_| known == Some(true)) else {
            return Ok(None);
        };
        let events = core.run_events(&exec.folder.run_events(run))?;
        let before = Self::among(&events, id, exec.folder.run_attachments(run));
        Ok(before.map(|mut before| {
            if let Some(to) = &mut before.to {
                to.execution = run.clone();
            }
            before
        }))
    }

    pub fn of_chat(
        core: &Core,
        project: &ProjectId,
        chat: &ChatId,
        id: &str,
    ) -> ApiResult<Option<Self>> {
        let runs = core.engine.chat_has(chat, id);
        if runs == Some(false) {
            return Ok(None);
        }
        let events = core.run_events(&core.layout.chat_events(project, chat))?;
        let folder = core.layout.chat_attachments(project, chat);
        let Some(mut before) = Self::among(&events, id, folder) else {
            return Ok(None);
        };
        before.unread = runs.is_none() && (before.unread || nothing_since(&events, id));
        Ok(Some(before))
    }

    fn among(events: &[EventEnvelope<ExecutionEvent>], id: &str, folder: PathBuf) -> Option<Self> {
        let find = |id: &str| {
            let found = events.iter().find(|e| sent_in_run(&e.event) == Some(id));
            found.map(|e| &e.event)
        };
        let to = |agent: &str| {
            Some(AgentRef {
                execution: ExecutionId::from(""),
                agent: agent.to_owned(),
            })
        };
        let message = |event: &ExecutionEvent| match event {
            ExecutionEvent::HumanMessage {
                agent,
                id,
                text,
                attachments,
                delivery,
                ..
            } => Some(Self {
                to: to(agent),
                delivery: *delivery,
                attachments: attachments.clone(),
                text: text.clone(),
                unread: messages::waits(events, agent, id),
                folder: folder.clone(),
                ..Self::default()
            }),
            _ => None,
        };
        let ahead = find(&pictures_ahead(id)).and_then(message);
        let Some(event) = find(id) else {
            return ahead.map(|ahead| Self {
                only_pictures: true,
                ..ahead
            });
        };
        let mut before = match event {
            ExecutionEvent::HumanAnswered {
                request,
                answer: HumanAnswer::Reply { text },
                ..
            } => Self {
                to: asker(events, request).and_then(to),
                answered: Some(request.clone()),
                text: text.clone(),
                ..Self::default()
            },
            event => message(event)?,
        };
        if let Some(ahead) = ahead {
            before.delivery = ahead.delivery;
            before.attachments = ahead.attachments;
            before.folder = ahead.folder;
            before.ahead = true;
        }
        Some(before)
    }

    /// Refuses another message under the same id. `to`: whom the client named.
    pub fn check(&self, to: Option<&AgentRef>, message: &UserMessage) -> ApiResult<()> {
        let same = to.is_none_or(|to| self.to.as_ref() == Some(to))
            && (self.only_pictures || self.text == message.text)
            && self.attachments.len() == message.images.len()
            && (self.attachments.iter().zip(&message.images))
                .all(|(kept, image)| same_picture(&self.folder, kept, image));
        match same {
            true => Ok(()),
            false => Err(ApiError::conflict(
                "key_reused",
                "this id was given to another message",
            )),
        }
    }

    /// Wakes the agent when the service stopped before it had the message. It is written: whatever
    /// happens here, the client knows that it was sent.
    pub async fn finish(
        &self,
        core: &Core,
        message: &UserMessage,
        sending: &Sending,
    ) -> ApiResult<()> {
        let Some(to) = self.to.as_ref().filter(|_| self.unread) else {
            return Ok(());
        };
        if (core.engine.agent_session(&to.execution, &to.agent)).is_some() {
            return Ok(());
        }
        let mut message = message.clone();
        if self.ahead {
            message.images.clear();
        }
        let sent = write_to(core, &to.execution, &to.agent, message, sending.clone());
        if let Err(error) = sent.await {
            tracing::warn!(agent = %to.agent, %error, "a message sent again still waits");
        }
        Ok(())
    }
}

/// The agent that asked.
fn asker<'a>(events: &'a [EventEnvelope<ExecutionEvent>], asked: &RequestId) -> Option<&'a str> {
    events.iter().find_map(|e| match &e.event {
        ExecutionEvent::HumanRequested { request, agent, .. } if request == asked => {
            agent.as_deref()
        }
        _ => None,
    })
}

/// The service stopped right after it wrote the message of a chat: nobody had it.
fn nothing_since(events: &[EventEnvelope<ExecutionEvent>], id: &str) -> bool {
    let after = (events.iter())
        .skip_while(|e| sent_in_run(&e.event) != Some(id))
        .skip(1);
    let mut others = after.filter(
        |e| !matches!(&e.event, ExecutionEvent::HumanMessage { agent, .. } if agent == CHAT_AGENT),
    );
    others.next().is_none()
}

/// A picture whose file is gone is known by its size.
fn same_picture(folder: &Path, kept: &Attachment, image: &ImageInput) -> bool {
    kept.media_type == image.media_type
        && kept.size == image.data.len() as u64
        && std::fs::read(folder.join(&kept.file)).map_or(true, |bytes| bytes == image.data)
}
