//! The tokens an execution used, per agent and in all.
//!
//! A total only counts the turns whose harness gave a figure. The others are counted apart, so
//! that a screen can say "at least": their cost is unknown, never zero.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::event::{AgentOutOfCredit, ExecutionEvent};
use crate::{AgentRunStatus, ExecutionStatus, TokenUsage};

/// The tokens of some turns.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenTotal {
    /// The sum of the turns that gave a figure. `None`: none did.
    pub known: Option<TokenUsage>,
    /// How many turns `known` stands for.
    pub known_turns: u32,
    /// Turns without a figure: their harness gives none, or they were cut.
    pub unknown_turns: u32,
}

impl TokenTotal {
    /// `known` is all there is: no turn is missing from it.
    pub fn is_complete(&self) -> bool {
        self.unknown_turns == 0
    }

    fn turn(&mut self, usage: Option<TokenUsage>) {
        match usage.and_then(TokenUsage::counted) {
            Some(usage) => {
                self.known = Some(self.known.map_or(usage, |known| known.plus(usage)));
                self.known_turns += 1;
            }
            None => self.unknown_turns += 1,
        }
    }

    fn add(&mut self, other: &Self) {
        self.known = match (self.known, other.known) {
            (Some(a), Some(b)) => Some(a.plus(b)),
            (a, b) => a.or(b),
        };
        self.known_turns += other.known_turns;
        self.unknown_turns += other.unknown_turns;
    }
}

/// The tokens of the agents of an execution. A turn that still runs is not counted yet.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tokens {
    /// By running id (`dev-1`). Absent: the agent ended no turn yet.
    #[serde(default)]
    agents: BTreeMap<String, TokenTotal>,
    /// Agents that did something since the end of their last turn.
    #[serde(default)]
    working: BTreeSet<String>,
}

impl Tokens {
    /// The turns of one agent.
    pub fn of(&self, agent: &str) -> TokenTotal {
        self.agents.get(agent).copied().unwrap_or_default()
    }

    /// The turns of every agent.
    pub fn total(&self) -> TokenTotal {
        let mut total = TokenTotal::default();
        for agent in self.agents.values() {
            total.add(agent);
        }
        total
    }

    pub(super) fn apply(&mut self, event: &ExecutionEvent) {
        match event {
            ExecutionEvent::AgentMessage { agent, .. }
            | ExecutionEvent::AgentImages { agent, .. }
            | ExecutionEvent::ToolCall { agent, .. } => {
                self.working.insert(agent.clone());
            }
            ExecutionEvent::AgentTurnCompleted { agent, usage, .. } => {
                self.ended(agent, *usage);
            }
            ExecutionEvent::AgentTurnStopped { agent, .. } => self.ended(agent, None),
            // The turn before was cut without a word: its process died, or lost its account.
            ExecutionEvent::AgentSessionStarted { agent, .. }
            | ExecutionEvent::AgentSignedOut { agent, .. }
            | ExecutionEvent::AgentOutOfCredit(AgentOutOfCredit { agent, .. })
            | ExecutionEvent::AgentStatusChanged {
                agent,
                status: AgentRunStatus::Succeeded | AgentRunStatus::Failed,
                ..
            } => self.cut(agent),
            ExecutionEvent::StatusChanged {
                status:
                    ExecutionStatus::Succeeded
                    | ExecutionStatus::Failed
                    | ExecutionStatus::Cancelled
                    | ExecutionStatus::Interrupted,
                ..
            } => {
                for agent in std::mem::take(&mut self.working) {
                    self.ended(&agent, None);
                }
            }
            _ => {}
        }
    }

    fn cut(&mut self, agent: &str) {
        if self.working.contains(agent) {
            self.ended(agent, None);
        }
    }

    fn ended(&mut self, agent: &str, usage: Option<TokenUsage>) {
        self.working.remove(agent);
        self.agents.entry(agent.to_owned()).or_default().turn(usage);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::StepId;
    use crate::projection::test_util::envelopes;
    use crate::projection::{ExecutionState, Projection};

    fn step() -> StepId {
        "build".into()
    }

    fn says(agent: &str) -> ExecutionEvent {
        ExecutionEvent::AgentMessage {
            step: step(),
            agent: agent.into(),
            text: "On it.".into(),
        }
    }

    fn ends(agent: &str, usage: Option<(u64, u64)>) -> ExecutionEvent {
        ExecutionEvent::AgentTurnCompleted {
            step: step(),
            agent: agent.into(),
            usage: usage.map(|(input_tokens, output_tokens)| TokenUsage {
                input_tokens,
                output_tokens,
                cached_input_tokens: None,
            }),
        }
    }

    fn status(agent: &str, status: AgentRunStatus) -> ExecutionEvent {
        ExecutionEvent::AgentStatusChanged {
            step: step(),
            agent: agent.into(),
            status,
        }
    }

    fn tokens(events: Vec<ExecutionEvent>) -> Tokens {
        ExecutionState::replay(&envelopes(events)).tokens
    }

    fn figures(total: TokenTotal) -> (Option<(u64, u64)>, u32, u32) {
        let known = total.known.map(|k| (k.input_tokens, k.output_tokens));
        (known, total.known_turns, total.unknown_turns)
    }

    #[test]
    fn the_turns_of_each_agent_add_up() {
        let tokens = tokens(vec![
            says("dev-1"),
            ends("dev-1", Some((100, 10))),
            says("dev-2"),
            ends("dev-2", None),
            says("dev-1"),
            ends("dev-1", Some((50, 5))),
            status("dev-1", AgentRunStatus::Succeeded),
            // It works: its turn is not over.
            says("dev-3"),
        ]);
        assert_eq!(figures(tokens.of("dev-1")), (Some((150, 15)), 2, 0));
        assert!(tokens.of("dev-1").is_complete());
        assert_eq!(figures(tokens.of("dev-2")), (None, 0, 1));
        assert_eq!(figures(tokens.of("dev-3")), (None, 0, 0));
        assert_eq!(figures(tokens.total()), (Some((150, 15)), 2, 1));
        assert!(!tokens.total().is_complete());
    }

    #[test]
    fn a_turn_that_was_cut_is_unknown_and_counts_once() {
        let stopped = ExecutionEvent::AgentTurnStopped {
            step: step(),
            agent: "dev-1".into(),
            waiting: Vec::new(),
        };
        let over = ExecutionEvent::StatusChanged {
            status: ExecutionStatus::Failed,
            reason: None,
        };
        let tokens = tokens(vec![
            says("dev-1"),
            stopped,
            says("dev-1"),
            status("dev-1", AgentRunStatus::Failed),
            says("dev-2"),
            over,
        ]);
        assert_eq!(figures(tokens.of("dev-1")), (None, 0, 2));
        assert_eq!(figures(tokens.of("dev-2")), (None, 0, 1));
    }

    #[test]
    fn a_turn_written_before_the_figures_is_unknown() {
        let old = r#"{"type":"agent_turn_completed","step":"build","agent":"dev-1"}"#;
        let event: ExecutionEvent = serde_json::from_str(old).unwrap();
        assert_eq!(event, ends("dev-1", None));
        assert_eq!(serde_json::to_string(&event).unwrap(), old);
        assert_eq!(figures(tokens(vec![event]).total()), (None, 0, 1));
    }

    #[test]
    fn zeros_are_unknown() {
        let total = tokens(vec![ends("dev-1", Some((0, 0)))]).total();
        assert_eq!(figures(total), (None, 0, 1));
    }
}
