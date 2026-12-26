//! [`TeamClient`] of the cached client: the offer and the team are read from the snapshot. Two
//! versions to compare go straight through (Git reads them: off the UI thread).

use super::*;
use crate::ServiceClient;
use crate::cache::{CachedClient, Key, Value};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum TeamKey {
    Proposal(TaskId),
    View(TaskId, Option<ExecutionId>),
}

#[derive(Debug, Clone)]
pub(crate) enum TeamValue {
    Proposal(Option<Box<TeamProposal>>),
    View(Option<Box<TeamView>>),
}

/// Time that passes is no news: the screens would read again for nothing.
impl PartialEq for TeamValue {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Proposal(a), Self::Proposal(b)) => a == b,
            (Self::View(Some(a)), Self::View(Some(b))) => {
                let mut a = a.clone();
                a.now = b.now;
                a == *b
            }
            (Self::View(a), Self::View(b)) => a.is_none() && b.is_none(),
            _ => false,
        }
    }
}

pub(crate) fn fetch(client: &dyn ServiceClient, key: &TeamKey) -> ClientResult<TeamValue> {
    Ok(match key {
        TeamKey::Proposal(task) => TeamValue::Proposal(client.team_proposal(task)?.map(Box::new)),
        TeamKey::View(task, run) => TeamValue::View(client.team(task, run.as_ref())?.map(Box::new)),
    })
}

impl TeamClient for CachedClient {
    fn team_proposal(&self, task: &TaskId) -> ClientResult<Option<TeamProposal>> {
        self.read(Key::Team(TeamKey::Proposal(task.clone())), |v| match v {
            Value::Team(TeamValue::Proposal(offer)) => Some(offer.as_deref().cloned()),
            _ => None,
        })
    }

    fn answer_team(&self, task: &TaskId, answer: &TeamAnswer) -> ClientResult<ExecutionId> {
        self.wrote(self.inner().answer_team(task, answer))
    }

    fn team(
        &self,
        task: &TaskId,
        execution: Option<&ExecutionId>,
    ) -> ClientResult<Option<TeamView>> {
        let key = TeamKey::View(task.clone(), execution.cloned());
        self.read(Key::Team(key), |v| match v {
            Value::Team(TeamValue::View(view)) => Some(view.as_deref().cloned()),
            _ => None,
        })
    }

    fn choose_for_agent(
        &self,
        task: &TaskId,
        execution: &ExecutionId,
        agent: &str,
        request: Option<&RequestId>,
        choice: TeamChoice,
    ) -> ClientResult<()> {
        let inner = self.inner();
        self.wrote(inner.choose_for_agent(task, execution, agent, request, choice))
    }

    fn choose_for_agent_from(
        &self,
        device: &DeviceRef,
        task: &TaskId,
        of: (&ExecutionId, &str),
        request: &RequestId,
        choice: TeamChoice,
    ) -> ClientResult<()> {
        let inner = self.inner();
        self.wrote(inner.choose_for_agent_from(device, task, of, request, choice))
    }

    fn restart_supervisor(
        &self,
        task: &TaskId,
        execution: &ExecutionId,
        request: Option<&RequestId>,
    ) -> ClientResult<()> {
        self.wrote(self.inner().restart_supervisor(task, execution, request))
    }

    fn versions(&self, task: &TaskId, which: &WhichVersions) -> ClientResult<VersionsView> {
        self.inner().versions(task, which)
    }

    fn settle_versions(
        &self,
        task: &TaskId,
        request: &RequestId,
        action: &VersionAction,
    ) -> ClientResult<Option<MarkedFile>> {
        self.wrote(self.inner().settle_versions(task, request, action))
    }

    fn settle_versions_from(
        &self,
        device: &DeviceRef,
        task: &TaskId,
        request: &RequestId,
        action: &VersionAction,
    ) -> ClientResult<Option<MarkedFile>> {
        let inner = self.inner();
        self.wrote(inner.settle_versions_from(device, task, request, action))
    }
}
