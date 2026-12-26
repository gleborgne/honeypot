//! Verdicts, loop exits and file claims.

use std::collections::BTreeMap;
use std::sync::atomic::Ordering;

use honeypot_core::StepId;

use crate::sync::lock;
use crate::tools::{AgentId, VerdictRecord};

use super::ExecutionCtx;

impl ExecutionCtx {
    // -----------------------------------------------------------------------
    // Verdicts, loop exits, claims
    // -----------------------------------------------------------------------

    /// Current position in the verdict history (verdicts recorded later are newer).
    pub fn verdict_mark(&self) -> u64 {
        self.verdict_counter.load(Ordering::SeqCst)
    }

    pub fn record_verdict(&self, record: VerdictRecord) {
        let n = self.verdict_counter.fetch_add(1, Ordering::SeqCst) + 1;
        lock(&self.verdicts).push((n, record));
    }

    /// A reviewer gave an answer that cannot be read. Whether it was its last try.
    pub fn wrong_answer(&self) -> bool {
        self.wrong_answers.fetch_add(1, Ordering::SeqCst) + 1 >= 2
    }

    pub fn gave_up_on_answer(&self) -> bool {
        self.wrong_answers.load(Ordering::SeqCst) >= 2
    }

    /// Latest verdict newer than `since` from an agent or a step called `from`.
    pub fn latest_verdict(&self, from: &str, since: u64) -> Option<VerdictRecord> {
        lock(&self.verdicts)
            .iter()
            .rev()
            .take_while(|(n, _)| *n > since)
            .find(|(_, v)| v.agent == from || v.step_local == from)
            .map(|(_, v)| v.clone())
    }

    pub fn request_loop_exit(&self, step: StepId) {
        lock(&self.loop_exits).insert(step);
    }

    pub fn clear_loop_exit(&self, step: &StepId) {
        lock(&self.loop_exits).remove(step);
    }

    pub fn loop_exit_requested(&self, step: &StepId) -> bool {
        lock(&self.loop_exits).contains(step)
    }

    /// The same path in two worktrees is two files.
    fn claim_key(&self, path: &str, agent: &AgentId) -> String {
        match self.with_agent(agent, |e| e.place.worktree.clone()) {
            Some(Some(worktree)) => format!("{worktree}:{path}"),
            _ => path.to_owned(),
        }
    }

    /// Records a claim and returns the other agents claiming the same file.
    pub fn claim(&self, path: &str, agent: &AgentId) -> Vec<AgentId> {
        let key = self.claim_key(path, agent);
        let mut claims = lock(&self.claims);
        let set = claims.entry(key).or_default();
        set.insert(agent.clone());
        set.iter().filter(|a| *a != agent).cloned().collect()
    }

    pub fn release_claim(&self, path: &str, agent: &AgentId) {
        let key = self.claim_key(path, agent);
        let mut claims = lock(&self.claims);
        if let Some(set) = claims.get_mut(&key) {
            set.remove(agent);
            if set.is_empty() {
                claims.remove(&key);
            }
        }
    }

    pub fn release_all_claims(&self, agent: &AgentId) {
        let mut claims = lock(&self.claims);
        claims.retain(|_, set| {
            set.remove(agent);
            !set.is_empty()
        });
    }

    /// File claims, by path.
    pub fn claims(&self) -> BTreeMap<String, Vec<AgentId>> {
        lock(&self.claims)
            .iter()
            .map(|(p, s)| (p.clone(), s.iter().cloned().collect()))
            .collect()
    }
}
