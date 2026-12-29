//! The timeline of a team: for each agent, when it worked and when it waited, and for whom.
//!
//! A pure function over the journal, like [`super::lanes`]: a run that is over or was restarted
//! gives the same lines as one that runs.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::{ExecutionState, Projection, WaitReason, lanes};
use crate::AgentRunStatus;
use crate::event::{EventEnvelope, ExecutionEvent};

/// Most spans of one agent. Above it, the shortest ones melt into the one before them.
pub const MAX_SPANS: usize = 200;

/// The line of one agent, in the order they were created.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamLane {
    pub agent: String,
    /// Oldest first, each one starting when the one before ends.
    pub spans: Vec<LaneSpan>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaneSpan {
    #[serde(flatten)]
    pub state: LaneState,
    pub from: Timestamp,
    /// `None`: it lasts. A lane that is over ends with a span that has no length.
    #[serde(default)]
    pub to: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum LaneState {
    Working,
    Waiting {
        reason: WaitReason,
        /// The agents it waits for; empty when it waits for the human or for a place.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        on: Vec<String>,
    },
    Done,
    Failed,
}

impl LaneState {
    fn is_over(&self) -> bool {
        matches!(self, Self::Done | Self::Failed)
    }
}

/// The lines of every agent of the run.
pub fn team_lanes(events: &[EventEnvelope<ExecutionEvent>]) -> Vec<TeamLane> {
    let mut out: Vec<TeamLane> = lanes(events)
        .into_iter()
        .map(|lane| TeamLane {
            agent: lane.id,
            spans: Vec::new(),
        })
        .collect();
    let mut run = ExecutionState::default();
    for envelope in events {
        run.apply(envelope);
        if !may_change_a_lane(&envelope.event) {
            continue;
        }
        for lane in &mut out {
            if let Some(now) = run.lane_state(&lane.agent) {
                lane.goes_on(now, envelope.ts);
            }
        }
    }
    for lane in &mut out {
        lane.shorten();
    }
    out
}

/// What an agent says or uses does not change whom it waits for.
fn may_change_a_lane(event: &ExecutionEvent) -> bool {
    !matches!(
        event,
        ExecutionEvent::AgentMessage { .. }
            | ExecutionEvent::AgentContext { .. }
            | ExecutionEvent::AgentProgress { .. }
            | ExecutionEvent::AgentRenamed { .. }
            | ExecutionEvent::AgentImages { .. }
    )
}

impl ExecutionState {
    /// What the agent does now; `None` for one nobody created yet.
    pub fn lane_state(&self, agent: &str) -> Option<LaneState> {
        let track = self.agents.get(agent)?;
        if self.team.is_out(agent) {
            return Some(LaneState::Failed);
        }
        if !track.status.is_live() {
            let done = track.status == AgentRunStatus::Succeeded;
            return Some(if done {
                LaneState::Done
            } else {
                LaneState::Failed
            });
        }
        let Some(wait) = self.agent_wait(agent) else {
            return Some(LaneState::Working);
        };
        let mut on = wait.agents;
        if track.status == AgentRunStatus::Asleep {
            // Asleep, it waits as much for the answer to what it asked another agent.
            for asked in self.mail.iter().filter(|m| m.is_open()) {
                let to = &asked.mail.to;
                if asked.mail.from == agent && self.agents.contains_key(to) && !on.contains(to) {
                    on.push(to.clone());
                }
            }
        }
        Some(LaneState::Waiting {
            reason: wait.reason,
            on,
        })
    }
}

impl TeamLane {
    fn goes_on(&mut self, state: LaneState, at: Timestamp) {
        if let Some(last) = self.spans.last_mut() {
            if last.state == state {
                return;
            }
            // The end of the run fails whoever still lived: it does not undo an end.
            last.to = Some(at);
            if last.from == at {
                self.spans.pop();
            }
        }
        if let Some(last) = self.spans.last_mut().filter(|l| l.state == state) {
            last.to = None;
            return;
        }
        let to = state.is_over().then_some(at);
        self.spans.push(LaneSpan {
            state,
            from: at,
            to,
        });
    }

    fn shorten(&mut self) {
        while self.spans.len() > MAX_SPANS {
            // The first and the last one say when it started and how it stands.
            let inner = 1..self.spans.len() - 1;
            let shortest = inner
                .min_by_key(|&i| {
                    let span = &self.spans[i];
                    span.to.unwrap_or(span.from).duration_since(span.from)
                })
                .expect("there are more than two spans");
            let gone = self.spans.remove(shortest);
            self.spans[shortest - 1].to = gone.to;
            let next = &self.spans[shortest];
            if next.state == self.spans[shortest - 1].state {
                let next = self.spans.remove(shortest);
                self.spans[shortest - 1].to = next.to;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::event::AgentMailSent;
    use crate::event::team::{TeamChoice, TeamEvent};
    use crate::projection::test_util::{Agents, agent_journal};

    fn words(lane: &TeamLane) -> Vec<String> {
        let word = |span: &LaneSpan| match &span.state {
            LaneState::Working => "works".to_owned(),
            LaneState::Waiting { reason, on } => format!("{reason:?} {}", on.join("+")),
            LaneState::Done => "done".to_owned(),
            LaneState::Failed => "failed".to_owned(),
        };
        lane.spans.iter().map(word).collect()
    }

    fn told(script: impl FnOnce(&mut Agents)) -> Vec<TeamLane> {
        team_lanes(&agent_journal(script))
    }

    /// Queued for a moment at the start: the lane begins there.
    fn after_start(lane: &TeamLane) -> Vec<String> {
        words(lane).split_off(1)
    }

    #[test]
    fn a_supervisor_waits_for_its_agents_until_they_are_done() {
        let lanes = told(|j| {
            j.agent("sup-1", None);
            j.agent("dev-2", Some("sup-1"));
            j.agent("dev-3", Some("sup-1"));
            j.status("sup-1", AgentRunStatus::Asleep);
            j.status("dev-3", AgentRunStatus::Succeeded);
            j.status("dev-2", AgentRunStatus::Succeeded);
            j.status("sup-1", AgentRunStatus::Running);
            j.status("sup-1", AgentRunStatus::Succeeded);
        });
        let expected = [
            "works",
            "Children dev-2+dev-3",
            "Children dev-2",
            "Children ",
            "works",
            "done",
        ];
        assert_eq!(after_start(&lanes[0]), expected);
        assert_eq!(after_start(&lanes[2]), ["works", "done"]);
        let ends = lanes[0].spans.windows(2);
        assert!(ends.into_iter().all(|w| w[0].to == Some(w[1].from)));
    }

    #[test]
    fn an_agent_that_asked_another_waits_for_it() {
        let lanes = told(|j| {
            j.agent("sup-1", None);
            j.agent("dev-2", Some("sup-1"));
            j.agent("dev-3", Some("sup-1"));
            j.events.push(ExecutionEvent::AgentMailSent(AgentMailSent {
                id: "m1".into(),
                to: "dev-3".into(),
                from: "dev-2".into(),
                from_name: "dev".into(),
                text: "Which port?".into(),
                needs_reply: true,
                reply_to: None,
                deadline: None,
            }));
            j.status("dev-2", AgentRunStatus::Asleep);
            j.status("dev-2", AgentRunStatus::Running);
        });
        assert_eq!(after_start(&lanes[1]), ["works", "Children dev-3", "works"]);
    }

    #[test]
    fn a_wait_for_named_agents_is_not_for_the_others() {
        let waits = |inputs: &[serde_json::Value]| {
            let lanes = told(|j| {
                j.agent("sup-1", None);
                for id in ["dev-2", "dev-3", "dev-4"] {
                    j.agent(id, Some("sup-1"));
                }
                j.events.push(ExecutionEvent::AgentMailSent(AgentMailSent {
                    id: "m1".into(),
                    to: "dev-4".into(),
                    from: "sup-1".into(),
                    from_name: "sup".into(),
                    text: "Which port?".into(),
                    needs_reply: true,
                    reply_to: None,
                    deadline: None,
                }));
                for (n, input) in inputs.iter().enumerate() {
                    let tool = "mcp__honeypot__wait_agent";
                    j.call("sup-1", &format!("w{n}"), tool, input.clone());
                }
            });
            words(&lanes[0]).pop().unwrap()
        };
        let (two, three) = (
            json!({ "agent_id": "dev-2" }),
            json!({ "agent_id": "dev-3" }),
        );
        assert_eq!(waits(std::slice::from_ref(&two)), "Children dev-2");
        assert_eq!(waits(&[two, three]), "Children dev-2+dev-3");
        let any = json!({ "any": ["dev-3", "dev-2"] });
        assert_eq!(waits(&[any]), "Children dev-2+dev-3");
        // A run it started is no agent of this one.
        assert_eq!(waits(&[json!({ "agent_id": "e-9" })]), "Children ");
    }

    #[test]
    fn a_failed_agent_is_failed_while_the_human_thinks() {
        let lanes = told(|j| {
            j.agent("dev-1", None);
            j.events.push(ExecutionEvent::Team(TeamEvent::Down {
                agent: "dev-1".into(),
                reason: "x".into(),
            }));
            j.status("dev-1", AgentRunStatus::WaitingMessage);
            j.events.push(ExecutionEvent::Team(TeamEvent::Chosen {
                agent: "dev-1".into(),
                choice: TeamChoice::Restart,
            }));
            j.status("dev-1", AgentRunStatus::Running);
        });
        let lane = after_start(&lanes[0]);
        assert_eq!(lane[..2], ["works", "failed"]);
        assert_eq!(lane.last().unwrap(), "works");
        assert_eq!(lanes[0].spans.last().unwrap().to, None);
    }

    #[test]
    fn a_long_life_keeps_its_two_hundred_longest_spans() {
        let lanes = told(|j| {
            j.agent("sup-1", None);
            j.agent("dev-2", Some("sup-1"));
            for n in 0..400 {
                let id = format!("w{n}");
                j.call("sup-1", &id, "wait_agent", json!({ "agent_id": "dev-2" }));
                j.result("sup-1", &id, json!("ok"), false);
            }
            j.status("sup-1", AgentRunStatus::Succeeded);
        });
        let spans = &lanes[0].spans;
        assert!(spans.len() <= MAX_SPANS && spans.len() > 1);
        assert_eq!(spans.last().unwrap().state, LaneState::Done);
        assert!(spans.windows(2).all(|w| w[0].to == Some(w[1].from)));
        assert!(spans.windows(2).all(|w| w[0].state != w[1].state));
    }
}
