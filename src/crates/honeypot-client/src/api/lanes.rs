//! The cockpit lanes: what each agent has been doing.

use super::*;
use honeypot_core::ExecutionEvent;
use std::collections::BTreeMap;

/// Tool calls of each agent, from the journal (the colored blocks of its lane).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AgentActivity {
    /// Kind of each tool call, oldest first, per agent name.
    pub calls: BTreeMap<String, Vec<BlockKind>>,
}

impl AgentActivity {
    /// Counts one journal event.
    pub fn record(&mut self, event: &ExecutionEvent) {
        if let ExecutionEvent::ToolCall { agent, tool, .. } = event {
            let kind = match tool_kind(tool) {
                LogKind::Write => BlockKind::Write,
                LogKind::Command => BlockKind::Command,
                LogKind::Mcp => BlockKind::Mcp,
                _ => BlockKind::Read,
            };
            self.calls.entry(agent.clone()).or_default().push(kind);
        }
    }
}

/// Most blocks shown in one lane: the latest calls.
const LANE_BLOCKS: usize = 12;

/// Consecutive calls of the same kind as one block, wider with more calls.
pub(super) fn blocks(calls: &[BlockKind]) -> Vec<(BlockKind, u8)> {
    let mut out: Vec<(BlockKind, u8)> = Vec::new();
    for kind in calls {
        match out.last_mut() {
            Some((last, width)) if last == kind => *width = width.saturating_add(1),
            _ => out.push((*kind, 1)),
        }
    }
    let skip = out.len().saturating_sub(LANE_BLOCKS);
    out.split_off(skip)
}

/// The cockpit lanes: one per agent of the execution. `waiting` names the agents that wait for
/// the human (a permission asked).
pub fn lanes(agents: &[ApiAgent], activity: &AgentActivity, waiting: &[String]) -> Vec<LaneView> {
    agents
        .iter()
        .map(|agent| {
            let calls = activity
                .calls
                .get(&agent.name)
                .map(Vec::as_slice)
                .unwrap_or_default();
            let harness = agent.harness.clone().unwrap_or_default();
            let status = match agent.status.as_str() {
                "succeeded" | "failed" => LaneStatus::Finished,
                // Waiting for a slot of its harness.
                "queued" => LaneStatus::WaitingFor(harness.clone()),
                "asleep" => LaneStatus::WaitingFor(honeypot_i18n::tr("ui.lane.its_agents")),
                _ if waiting.contains(&agent.name) => {
                    LaneStatus::WaitingFor(honeypot_i18n::tr("ui.lane.you"))
                }
                _ => match calls.last() {
                    Some(BlockKind::Write) => LaneStatus::Writing,
                    Some(BlockKind::Command) => LaneStatus::RunningTests,
                    _ => LaneStatus::Reading,
                },
            };
            LaneView {
                name: agent.name.clone(),
                harness,
                blocks: blocks(calls),
                status,
                last_activity: agent.last_activity_at,
            }
        })
        .collect()
}
