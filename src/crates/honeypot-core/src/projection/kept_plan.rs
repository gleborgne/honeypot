//! The plan of an agent across the messages of the human. A message starts without a plan; when
//! the agent answers without a new one, as after a question, the plan of before is shown again.

use jiff::Timestamp;

use super::ExecutionState;
use super::execution::AgentTrack;

impl AgentTrack {
    fn put_plan_back(&mut self) {
        let kept = self.earlier_plan.take();
        if self.progress.is_none() {
            self.progress = kept;
        }
    }
}

impl ExecutionState {
    /// A new message reached the agent.
    pub(super) fn plan_put_aside(&mut self, agent: &str) {
        if let Some(track) = self.agents.get_mut(agent)
            && let Some(plan) = track.progress.take()
        {
            track.earlier_plan = Some(plan);
        }
    }

    pub(super) fn plan_finished(&mut self, agent: &str, at: Timestamp) {
        if let Some(track) = self.agents.get_mut(agent)
            && let Some(before) = track.progress.clone()
        {
            let mut finished = before.clone();
            finished.finish();
            let chief = track.parent.is_none();
            (self.work).plan_changed(agent, chief, Some(&before), &finished, at);
            track.progress = Some(finished);
        }
    }

    /// The agent answered, or stopped.
    pub(super) fn plan_put_back(&mut self, agent: &str) {
        if let Some(track) = self.agents.get_mut(agent) {
            track.put_plan_back();
        }
    }
}
