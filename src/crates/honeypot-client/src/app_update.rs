//! Holding the work of the service for an update of HoneyPot (`/update-hold`).
//!
//! [`UpdateClient`] is a supertrait of [`super::ServiceClient`]; the demo is in
//! `mock/app_update.rs`. Its calls block and are never cached: they are made off the UI thread.

use honeypot_core::{ExecutionId, TaskId};
use jiff::Timestamp;
use reqwest::Method;
use serde::Deserialize;
use serde_json::json;

use super::cache::CachedClient;
use super::http::HttpClient;
use super::{ClientError, ClientResult, api};

/// Who still works, and what the last update did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct HoldState {
    pub held: bool,
    /// Nothing is lost if the service stops now.
    pub ready: bool,
    pub runs: Vec<HeldRun>,
    /// How many chats are answering.
    pub chats: usize,
    /// The concierge is writing.
    pub concierge: bool,
    /// Only when the service started after an update.
    pub last: Option<LastUpdate>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct HeldRun {
    pub execution: ExecutionId,
    #[serde(default)]
    pub task: Option<TaskId>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub at_rest: bool,
    #[serde(default)]
    pub waits_for_human: bool,
    /// Cut now, it plays its step again from the beginning.
    #[serde(default)]
    pub starts_step_again: bool,
    #[serde(default)]
    pub agents: Vec<HeldAgent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct HeldAgent {
    pub name: String,
    pub state: HeldAgentState,
    #[serde(default)]
    pub since: Option<Timestamp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HeldAgentState {
    Working,
    WaitsForHuman,
    #[serde(other)]
    AtRest,
}

/// What became of the runs an update stopped.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct LastUpdate {
    /// How many agents went on with their work.
    pub resumed: usize,
    /// The tasks that still wait for the human.
    pub waiting: Vec<StoppedTask>,
    /// The tasks whose run did not go on.
    pub stopped: Vec<StoppedTask>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct StoppedTask {
    pub task: TaskId,
    #[serde(default)]
    pub title: String,
}

pub trait UpdateClient {
    /// `None`: the service is older than this route.
    fn hold_state(&self) -> ClientResult<Option<HoldState>> {
        Ok(None)
    }
    /// The agents end their turn, nothing new starts. `resume`: their runs go on by themselves
    /// after the restart.
    fn hold_work(&self, resume: bool) -> ClientResult<HoldState> {
        let _ = resume;
        Err(ClientError::NotFound("update-hold".into()))
    }
    /// No update after all: the work goes on.
    fn release_work(&self) -> ClientResult<()> {
        Ok(())
    }
}

const PATH: &str = "/update-hold";

fn read(text: &str) -> ClientResult<HoldState> {
    serde_json::from_str(text).map_err(|e| ClientError::BadResponse(e.to_string()))
}

impl UpdateClient for HttpClient {
    fn hold_state(&self) -> ClientResult<Option<HoldState>> {
        match self.send_raw(Method::GET, PATH, None)? {
            (404, _) => Ok(None),
            (200..=299, text) => read(&text).map(Some),
            (status, text) => Err(api::error_from(status, &text)),
        }
    }

    fn hold_work(&self, resume: bool) -> ClientResult<HoldState> {
        read(&self.send(Method::POST, PATH, Some(&json!({ "resume": resume })))?)
    }

    fn release_work(&self) -> ClientResult<()> {
        self.send(Method::DELETE, PATH, None).map(drop)
    }
}

impl UpdateClient for CachedClient {
    fn hold_state(&self) -> ClientResult<Option<HoldState>> {
        self.inner().hold_state()
    }

    fn hold_work(&self, resume: bool) -> ClientResult<HoldState> {
        self.inner().hold_work(resume)
    }

    fn release_work(&self) -> ClientResult<()> {
        self.inner().release_work()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_newer_service_may_say_more() {
        let state = read(
            r#"{"held": true, "ready": false, "chats": 1, "new": 3, "runs": [
                {"execution": "e1", "title": "Audit", "agents": [
                    {"id": "a", "name": "audit", "state": "working", "since": "2026-12-30T10:00:00Z"},
                    {"id": "b", "name": "other", "state": "something_new"}]}],
                "last": {"from": "0.2.0", "resumed": 2, "waiting": [{"task": "t", "title": "Export"}]}}"#,
        )
        .unwrap();
        assert!(state.held && !state.concierge);
        let agents = &state.runs[0].agents;
        assert!(agents[0].since.is_some());
        assert_eq!(agents[1].state, HeldAgentState::AtRest);
        let last = state.last.unwrap();
        assert_eq!(
            (last.resumed, last.waiting[0].title.as_str()),
            (2, "Export")
        );
        assert!(last.stopped.is_empty());
    }
}
