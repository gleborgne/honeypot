//! `wait_agent`: waiting for some agents of a team without missing the failure of another.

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
    /// Other agents of the team, which failed meanwhile. Not empty: the wait was cut short,
    /// `results` may lack some agents.
    pub failed: Vec<SubAgentResult>,
}

/// The children one `wait_agent` waits for. While it exists, their end goes to this wait and
/// not to another one.
struct Watch<'a> {
    team: &'a Team,
    ids: Vec<AgentId>,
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
        Ok(Self { team, ids })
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
    /// Until `ids` (every child when empty) have ended, or until another child the agent
    /// needs has failed. What it returns counts as read.
    pub async fn wait_for(&self, ids: Vec<AgentId>) -> Result<Waited, ToolError> {
        let watch = Watch::new(self, ids)?;
        let mut changes = self.changes.subscribe();
        loop {
            changes.mark_unchanged();
            let (results, all) = watch.results();
            let failed = if all {
                Vec::new()
            } else {
                self.take_failures()
            };
            if all || !failed.is_empty() {
                self.mark_told(results.iter().map(|r| r.agent.clone()));
                return Ok(Waited { results, failed });
            }
            if changes.changed().await.is_err() {
                return Ok(Waited::default());
            }
        }
    }
}
