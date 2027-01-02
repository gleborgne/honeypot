//! [`BoardClient`](super::BoardClient) of the cached client: reads from the snapshot.

use super::*;
use crate::cache::{CachedClient, Key, Value};
use crate::{ClientResult, OutgoingMessage};
use honeypot_api::changes::{Change, Topic};
use honeypot_core::{AgentRef, ItemStatus, RequestId, TaskId};

/// Reads a value of the cache; the last argument is a variant of [`Value`].
macro_rules! cached {
    ($client:expr, $key:expr, $variant:ident) => {
        $client.read($key, |v| match v {
            Value::$variant(x) => Some(x.clone()),
            _ => None,
        })
    };
}

impl BoardClient for CachedClient {
    fn add_point(
        &self,
        task: &TaskId,
        text: &str,
        review: bool,
        replaces: Option<u64>,
    ) -> ClientResult<()> {
        self.wrote(self.inner().add_point(task, text, review, replaces))
    }
    fn review_points(
        &self,
        task: &TaskId,
        request: &RequestId,
        points: &[u64],
        comment: &str,
        words: ReviewWords,
    ) -> ClientResult<()> {
        let inner = self.inner();
        self.wrote(inner.review_points(task, request, points, comment, words))
    }

    fn board(&self) -> ClientResult<Vec<BoardTask>> {
        cached!(self, Key::Board, Board)
    }

    fn board_task(&self, task: &TaskId) -> ClientResult<BoardTask> {
        cached!(self, Key::BoardTask(task.clone()), BoardTask).map(|t| *t)
    }

    fn add_task(&self, new: NewTask) -> ClientResult<TaskId> {
        self.wrote(self.inner().add_task(new))
    }

    fn change_task(&self, task: &TaskId, change: TaskChange) -> ClientResult<()> {
        self.wrote(self.inner().change_task(task, change))
    }

    fn accept_proposal(&self, proposal: &RequestId) -> ClientResult<TaskId> {
        self.wrote(self.inner().accept_proposal(proposal))
    }

    fn link_task(&self, task: &TaskId, links: Links) -> ClientResult<()> {
        self.wrote(self.inner().link_task(task, links))
    }

    fn schedule_task(
        &self,
        task: &TaskId,
        at: &str,
        options: crate::LaunchOptions,
    ) -> ClientResult<()> {
        self.wrote(self.inner().schedule_task(task, at, options))
    }

    fn unschedule_task(&self, task: &TaskId) -> ClientResult<()> {
        self.wrote(self.inner().unschedule_task(task))
    }

    fn add_dependency(&self, task: &TaskId, on: &TaskId) -> ClientResult<()> {
        self.wrote(self.inner().add_dependency(task, on))
    }

    fn remove_dependency(&self, task: &TaskId, on: &TaskId) -> ClientResult<()> {
        self.wrote(self.inner().remove_dependency(task, on))
    }

    /// Always fresh: the human decides on it (call it off the UI thread).
    fn task_bytes(&self, task: &TaskId) -> ClientResult<u64> {
        self.inner().task_bytes(task)
    }

    fn deletion_preview(&self, task: &TaskId) -> ClientResult<DeletionPreview> {
        self.inner().deletion_preview(task)
    }

    fn delete_task(&self, task: &TaskId, token: &str) -> ClientResult<DeletionReport> {
        self.wrote(self.inner().delete_task(task, token))
    }

    fn thread(&self, task: &TaskId) -> ClientResult<TaskThread> {
        cached!(self, Key::Thread(task.clone()), Thread).map(|t| *t)
    }

    fn request_step(
        &self,
        task: &TaskId,
        agent: &AgentRef,
        seq: u64,
    ) -> ClientResult<Vec<honeypot_core::projection::requests::Evidence>> {
        self.inner().request_step(task, agent, seq)
    }

    fn write_to_task(
        &self,
        task: &TaskId,
        message: OutgoingMessage,
        to: Option<AgentRef>,
    ) -> ClientResult<Written> {
        let sent = self.inner().write_to_task(task, message, to);
        let touched = |written: &Written| Change {
            // The agent may be woken, or the concierge asked.
            execution: written.to.as_ref().map(|to| to.execution.clone()),
            ..Change::in_task(task.clone(), &[Topic::Talk, Topic::Work, Topic::Concierge])
        };
        self.wrote_message(sent, touched, |written| {
            let talk = (written.to.as_ref())
                .map(|to| Key::Transcript(to.execution.clone(), to.agent.clone()));
            [Key::Thread(task.clone()), Key::TaskAgents(task.clone())]
                .into_iter()
                .chain(talk)
                .collect()
        })
    }

    fn task_agents(&self, task: &TaskId) -> ClientResult<Vec<RunAgents>> {
        cached!(self, Key::TaskAgents(task.clone()), TaskAgents)
    }

    fn documents(&self, task: &TaskId) -> ClientResult<Vec<DocumentSummary>> {
        cached!(self, Key::Documents(task.clone()), Documents)
    }

    fn document(&self, task: &TaskId, name: &str) -> ClientResult<DocumentDetail> {
        cached!(self, Key::Document(task.clone(), name.to_owned()), Document).map(|d| *d)
    }

    fn set_item(
        &self,
        task: &TaskId,
        document: &str,
        item: &str,
        status: ItemStatus,
        note: Option<String>,
    ) -> ClientResult<()> {
        let set = self.inner().set_item(task, document, item, status, note);
        self.wrote_task(task, &[Topic::Work], set)
    }

    fn notes(&self, task: &TaskId) -> ClientResult<Vec<TaskNote>> {
        cached!(self, Key::Notes(task.clone()), Notes)
    }
}
