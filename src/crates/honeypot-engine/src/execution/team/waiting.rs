//! `wait_agent`: waiting for some agents of a team without missing the failure of another.

use std::sync::atomic::Ordering;

use crate::sync::lock;
use crate::tools::{AgentId, SubAgentResult, ToolError};

use super::Team;

#[cfg(test)]
mod tests;

/// How a wait ended.
#[derive(Debug, Default)]
pub(crate) struct Waited {
    /// The agents waited for that have ended.
    pub results: Vec<SubAgentResult>,
    /// Other agents of the team, which failed meanwhile.
    pub failed: Vec<SubAgentResult>,
}

/// The children one `wait_agent` waits for. While it exists, their end goes to this wait and
/// not to another one.
pub(crate) struct Watch<'a> {
    team: &'a Team,
    ids: Vec<AgentId>,
    /// `Team::cuts` at its start.
    cuts: u64,
}

impl<'a> Watch<'a> {
    fn new(team: &'a Team, ids: Vec<AgentId>) -> Result<Self, ToolError> {
        let mut children = lock(&team.children);
        let ids = if ids.is_empty() {
            children.keys().cloned().collect()
        } else {
            ids
        };
        if let Some(id) = ids.iter().find(|id| !children.contains_key(id)) {
            return Err(ToolError::invalid(format!(
                "{id} is not one of your agents"
            )));
        }
        for id in &ids {
            if let Some(child) = children.get_mut(id) {
                child.waits += 1;
            }
        }
        let cuts = team.cuts.load(Ordering::SeqCst);
        Ok(Self { team, ids, cuts })
    }

    /// The results known so far, and whether they are all there.
    fn results(&self) -> (Vec<SubAgentResult>, bool) {
        let results: Vec<_> = self
            .ids
            .iter()
            .filter_map(|id| self.team.result(id).flatten())
            .collect();
        let all = results.len() == self.ids.len();
        (results, all)
    }

    /// Until every agent waited for has ended, another one the agent needs has failed, or
    /// another call of `wait_agent` brought news. It only looks: nothing counts as read before
    /// [`Watch::take`].
    pub async fn ready(&self) {
        let mut changes = self.team.changes.subscribe();
        loop {
            changes.mark_unchanged();
            let cut = self.team.cuts.load(Ordering::SeqCst) != self.cuts;
            if cut || self.results().1 || self.team.has_failures() {
                return;
            }
            if changes.changed().await.is_err() {
                return;
            }
        }
    }

    /// What there is to say now. It counts as read.
    pub fn take(&self) -> Waited {
        let (results, all) = self.results();
        let failed = if all {
            Vec::new()
        } else {
            self.team.take_failures()
        };
        self.team.mark_told(results.iter().map(|r| r.agent.clone()));
        Waited { results, failed }
    }
}

impl Drop for Watch<'_> {
    fn drop(&mut self) {
        let mut children = lock(&self.team.children);
        for id in &self.ids {
            if let Some(child) = children.get_mut(id) {
                child.waits -= 1;
            }
        }
        drop(children);
        // A failure this wait did not read concerns the others again.
        self.team.changes.send_modify(|n| *n += 1);
    }
}

impl Team {
    /// Starts to wait for `ids` (every child when empty).
    pub fn watch(&self, ids: Vec<AgentId>) -> Result<Watch<'_>, ToolError> {
        Watch::new(self, ids)
    }

    /// One call of `wait_agent` brings news the agent has to act on. A harness gives it the
    /// results of the calls it made together only once they have all ended: the others end too.
    pub fn cut_waits(&self) {
        self.cuts.fetch_add(1, Ordering::SeqCst);
        self.changes.send_modify(|n| *n += 1);
    }
}
