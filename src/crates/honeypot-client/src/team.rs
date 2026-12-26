//! The team of a task (lot 5): the one HoneyPot offers for a plan, the agents at work and who
//! waits for whom, one that failed, and two versions of a file to compare.
//!
//! What the screens show is worked out by `honeypot_core::team_view`, as the service sends it.
//! The demo is in `mock/team.rs`. Routes: `honeypot-service/API.md`, "Team".

use honeypot_core::answered::DeviceRef;
use honeypot_core::team_view::{MarkedFile, TeamProposal, TeamView, VersionAction, VersionsView};
use honeypot_core::{ExecutionId, RequestId, TaskId, TeamChoice};
use serde::Serialize;

use crate::{ClientError, ClientResult};

mod cached;
mod http;

pub(crate) use cached::{TeamKey, TeamValue, fetch};

#[cfg(test)]
mod tests;

/// The answer to a [`TeamProposal`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct TeamAnswer {
    /// Several agents; `false`: one agent carries out the whole plan.
    pub start: bool,
    /// The parts whose model the human changed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<PartModel>,
    /// [`TeamProposal::document`], the plan the human read. Another one is refused
    /// (`team_plan_changed`): two plans can have the same version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub document: Option<String>,
    /// [`TeamProposal::version`]: refused (`team_plan_changed`) when the plan changed since.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    /// The revision of the code that waits with the plan, as it was shown. Refused
    /// (`code_changed`) when a phone answers for another one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seen: Option<String>,
    /// The paired phone it comes from; `None`: this machine.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<DeviceRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PartModel {
    /// The id of the part.
    pub id: String,
    pub model: String,
}

/// Which two versions to compare.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum WhichVersions {
    /// Those the human settles.
    Request(RequestId),
    /// A file several agents write, as each one has it now. Only read.
    Shared {
        execution: ExecutionId,
        repo: String,
        path: String,
        /// The two agents; `None`: the first two.
        between: Option<(String, String)>,
    },
}

impl WhichVersions {
    /// The answer to `request` is about these versions.
    pub fn is_settled_by(&self, request: &RequestId) -> bool {
        matches!(self, Self::Request(asked) if asked == request)
    }
}

fn unknown<T>() -> ClientResult<T> {
    Err(ClientError::NotFound("team".into()))
}

/// The defaults answer "not found" (test clients). Every write runs off the UI thread.
pub trait TeamClient {
    /// `None`: nothing is offered now.
    fn team_proposal(&self, task: &TaskId) -> ClientResult<Option<TeamProposal>> {
        let _ = task;
        unknown()
    }
    /// Starts the team, or a single agent. Returns the run that carries out the plan. The offer
    /// never returns for this version of the plan.
    fn answer_team(&self, task: &TaskId, answer: &TeamAnswer) -> ClientResult<ExecutionId> {
        let _ = (task, answer);
        unknown()
    }
    /// `execution`: `None` for the last run with several agents. `None` when there is none.
    fn team(
        &self,
        task: &TaskId,
        execution: Option<&ExecutionId>,
    ) -> ClientResult<Option<TeamView>> {
        let _ = (task, execution);
        unknown()
    }
    /// What becomes of an agent that failed: one of [`MemberDown::choices`]. `request`: the
    /// [`MemberDown::request`] the human read. Refused (`agent_not_down`) when somebody chose
    /// already, or when the agent failed again since.
    ///
    /// [`MemberDown::choices`]: honeypot_core::team_view::MemberDown::choices
    /// [`MemberDown::request`]: honeypot_core::team_view::MemberDown::request
    fn choose_for_agent(
        &self,
        task: &TaskId,
        execution: &ExecutionId,
        agent: &str,
        request: Option<&RequestId>,
        choice: TeamChoice,
    ) -> ClientResult<()> {
        let _ = (task, execution, agent, request, choice);
        unknown()
    }
    /// [`Self::choose_for_agent`], recorded as the choice of `device`.
    fn choose_for_agent_from(
        &self,
        device: &DeviceRef,
        task: &TaskId,
        (execution, agent): (&ExecutionId, &str),
        request: &RequestId,
        choice: TeamChoice,
    ) -> ClientResult<()> {
        let _ = device;
        self.choose_for_agent(task, execution, agent, Some(request), choice)
    }
    /// `request`: as in [`TeamClient::choose_for_agent`].
    fn restart_supervisor(
        &self,
        task: &TaskId,
        execution: &ExecutionId,
        request: Option<&RequestId>,
    ) -> ClientResult<()> {
        let _ = (task, execution, request);
        unknown()
    }
    fn versions(&self, task: &TaskId, which: &WhichVersions) -> ClientResult<VersionsView> {
        let _ = (task, which);
        unknown()
    }
    /// Returns the file to open for [`VersionAction::Unite`], nothing for the other ones.
    /// [`VersionAction::United`] is refused (`versions_not_united`) while marks remain in it.
    fn settle_versions(
        &self,
        task: &TaskId,
        request: &RequestId,
        action: &VersionAction,
    ) -> ClientResult<Option<MarkedFile>> {
        let _ = (task, request, action);
        unknown()
    }
    /// [`Self::settle_versions`], recorded as the choice of `device`.
    fn settle_versions_from(
        &self,
        device: &DeviceRef,
        task: &TaskId,
        request: &RequestId,
        action: &VersionAction,
    ) -> ClientResult<Option<MarkedFile>> {
        let _ = device;
        self.settle_versions(task, request, action)
    }
}
