//! `wait_agent`: waiting for some agents of a team without missing the failure of another.

use std::sync::atomic::Ordering;
use std::time::Duration;

use tokio::time::Instant;

use crate::sync::lock;
use crate::tools::{AgentId, SubAgentResult, ToolError};

use super::{Child, Team};

#[cfg(test)]
mod tests;

/// Calls an agent makes together reach the engine this close to one another.
const TOGETHER: Duration = Duration::from_millis(250);

/// How a wait ended.
#[derive(Debug, Default)]
pub(crate) struct Waited {
    /// The agents waited for that have ended. A wait for any of them takes one.
    pub results: Vec<SubAgentResult>,
    /// Other agents of the team, which failed meanwhile.
    pub failed: Vec<SubAgentResult>,
    /// The agents waited for whose result is still to come, or to take.
    pub remaining: Vec<AgentId>,
}

/// When a wait is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Until {
    /// Every agent has ended.
    All,
    /// One of them has, whose result was not read yet.
    Any,
}

/// The children one `wait_agent` waits for. While it exists, their end goes to this wait and
/// not to another one.
pub(crate) struct Watch<'a> {
    team: &'a Team,
    ids: Vec<AgentId>,
    until: Until,
    /// `Team::cuts` at its start. `None`: it came with a call whose news it has to let through.
    cuts: Option<u64>,
}

impl<'a> Watch<'a> {
    fn new(team: &'a Team, ids: Vec<AgentId>, until: Until) -> Result<Self, ToolError> {
        let mut children = lock(&team.children);
        let mut ids = if ids.is_empty() {
            children.keys().cloned().collect()
        } else {
            ids
        };
        if let Some(id) = ids.iter().find(|id| !children.contains_key(id)) {
            return Err(ToolError::invalid(format!(
                "{id} is not one of your agents"
            )));
        }
        if until == Until::Any {
            ids.sort();
            ids.dedup();
            ids.retain(|id| children.get(id).is_some_and(|c| !c.told));
            if ids.is_empty() {
                return Err(ToolError::invalid(
                    "you already have the result of each of these agents: `read_result` gives \
                     them again",
                ));
            }
        }
        for id in &ids {
            if let Some(child) = children.get_mut(id) {
                child.waits += 1;
            }
        }
        let just_cut = lock(&team.last_cut).is_some_and(|at| at.elapsed() < TOGETHER);
        let cuts = (!just_cut).then(|| team.cuts.load(Ordering::SeqCst));
        Ok(Self {
            team,
            ids,
            until,
            cuts,
        })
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

    fn is_over(&self) -> bool {
        match self.until {
            Until::All => self.results().1,
            Until::Any => {
                let children = lock(&self.team.children);
                let mut left = (self.ids.iter())
                    .filter_map(|id| children.get(id))
                    .filter(|c| !c.told)
                    .peekable();
                // Nothing left: other waits took them all.
                left.peek().is_none() || left.any(Child::has_ended)
            }
        }
    }

    /// Until the agents waited for have ended, another one the agent needs has failed, or
    /// another call of `wait_agent` brought news. It only looks: nothing counts as read before
    /// [`Watch::take`].
    pub async fn ready(&self) {
        let mut changes = self.team.changes.subscribe();
        loop {
            changes.mark_unchanged();
            let cut = self.cuts != Some(self.team.cuts.load(Ordering::SeqCst));
            if cut || self.is_over() || self.team.has_failures() {
                return;
            }
            if changes.changed().await.is_err() {
                return;
            }
        }
    }

    /// What there is to say now. It counts as read.
    pub fn take(&self) -> Waited {
        match self.until {
            Until::All => {
                let (results, all) = self.results();
                let failed = if all {
                    Vec::new()
                } else {
                    self.team.take_failures()
                };
                self.team.mark_told(results.iter().map(|r| r.agent.clone()));
                Waited {
                    results,
                    failed,
                    remaining: self.running(),
                }
            }
            Until::Any => {
                let (first, remaining) = self.take_first();
                Waited {
                    failed: if first.is_some() {
                        Vec::new()
                    } else {
                        self.team.take_failures()
                    },
                    results: first.into_iter().collect(),
                    remaining,
                }
            }
        }
    }

    fn running(&self) -> Vec<AgentId> {
        let children = lock(&self.team.children);
        let runs = |id: &&AgentId| children.get(*id).is_some_and(|c| !c.has_ended());
        self.ids.iter().filter(runs).cloned().collect()
    }

    /// The result of the agent that ended first among the unread ones, and what is left to wait
    /// for. In one go: two waits never get the same one.
    fn take_first(&self) -> (Option<SubAgentResult>, Vec<AgentId>) {
        let mut children = lock(&self.team.children);
        let first = self
            .ids
            .iter()
            .filter_map(|id| Some((children.get(id).filter(|c| !c.told)?.ending.at()?, id)))
            .min();
        let result = first.and_then(|(_, id)| {
            let child = children.get_mut(id)?;
            child.told = true;
            child.ending.result.borrow().clone()
        });
        let left = |id: &&AgentId| children.get(*id).is_some_and(|c| !c.told);
        (result, self.ids.iter().filter(left).cloned().collect())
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
    pub fn watch(&self, ids: Vec<AgentId>, until: Until) -> Result<Watch<'_>, ToolError> {
        Watch::new(self, ids, until)
    }

    /// One call of `wait_agent` brings news the agent has to act on. A harness gives it the
    /// results of the calls it made together only once they have all ended: the others end too,
    /// and so do those on their way.
    pub fn cut_waits(&self) {
        *lock(&self.last_cut) = Some(Instant::now());
        self.cuts.fetch_add(1, Ordering::SeqCst);
        self.changes.send_modify(|n| *n += 1);
    }
}
