//! Steps and lanes of the demo executions.

use super::*;
use honeypot_core::{ExecutionStatus, StepId, StepState};

pub(in crate::mock) fn azure_steps() -> Vec<StepView> {
    use StepKind::*;
    use StepState::*;
    // Started and ended, in minutes before the demo's "now".
    let s = |id: &str, kind, state, detail: &str, times: (Option<i64>, Option<i64>)| StepView {
        id: StepId::from(id),
        kind,
        state,
        detail: detail.into(),
        started_at: times.0.map(|m| mock_ago(m * 60)),
        ended_at: times.1.map(|m| mock_ago(m * 60)),
    };
    let none = (None, None);
    vec![
        s(
            "spec",
            Agent,
            Succeeded,
            "Codex gpt-5",
            (Some(24), Some(20)),
        ),
        s(
            "validation-plan",
            HumanGate,
            Succeeded,
            "",
            (Some(20), Some(18)),
        ),
        s(
            "implementation",
            Supervised,
            Running,
            "3 agents",
            (Some(18), None),
        ),
        s("review", Loop, Queued, "review-adverse · 0/3", none),
        s("relecture-humaine", HumanGate, Queued, "relecture", none),
        s("push", Action, Queued, "git.push", none),
        s("pr", Action, Queued, "pr.create", none),
    ]
}

pub(in crate::mock) fn azure_lanes() -> Vec<LaneView> {
    use BlockKind::*;
    let lane = |name: &str, harness: &str, blocks: &[(BlockKind, u8)], status| LaneView {
        name: name.into(),
        harness: harness.into(),
        blocks: blocks.to_vec(),
        // Seconds since its last event: dev-2 is silent for long (its tests run).
        last_activity: Some(mock_ago(match name {
            "superviseur" => 40,
            "dev-1" => 12,
            "dev-2" => 7 * 60 + 5,
            _ => 6 * 60,
        })),
        status,
    };
    vec![
        lane(
            "superviseur",
            "claude · opus",
            &[
                (Read, 2),
                (Mcp, 1),
                (Idle, 3),
                (Mcp, 1),
                (Idle, 4),
                (Mcp, 1),
            ],
            LaneStatus::WaitingFor("dev-2".into()),
        ),
        lane(
            "dev-1",
            "claude · sonnet",
            &[
                (Read, 3),
                (Write, 2),
                (Command, 1),
                (Write, 3),
                (Read, 1),
                (Write, 2),
            ],
            LaneStatus::Writing,
        ),
        lane(
            "dev-2",
            "codex",
            &[(Read, 2), (Write, 3), (Command, 2), (Command, 1), (Mcp, 1)],
            LaneStatus::RunningTests,
        ),
        lane(
            "dev-3",
            "codex",
            &[(Read, 4), (Write, 1), (Mcp, 1), (Idle, 5)],
            LaneStatus::Finished,
        ),
    ]
}

/// Steps of any other task, derived from its orchestration and progress.
pub(in crate::mock) fn derived_steps(
    orch: &OrchestrationSummary,
    done: usize,
    status: ExecutionStatus,
) -> Vec<StepView> {
    orch.steps
        .iter()
        .enumerate()
        .map(|(i, st)| {
            let state = if i < done || status == ExecutionStatus::Succeeded {
                StepState::Succeeded
            } else if i == done {
                match status {
                    ExecutionStatus::Running => StepState::Running,
                    ExecutionStatus::WaitingAnswer | ExecutionStatus::WaitingReview => {
                        StepState::WaitingHuman
                    }
                    ExecutionStatus::Failed | ExecutionStatus::Cancelled => StepState::Failed,
                    _ => StepState::Queued,
                }
            } else {
                StepState::Queued
            };
            // Done steps end 7 min apart, the last one 3 min ago; the current one started then.
            let finished = if status == ExecutionStatus::Succeeded {
                orch.steps.len()
            } else {
                done
            };
            let minutes = |m: usize| Some(mock_ago(m as i64 * 60));
            let (started_at, ended_at) = match state {
                StepState::Succeeded => {
                    let end = 3 + 7 * finished.saturating_sub(i + 1);
                    (minutes(end + 3 + (i % 3) * 2), minutes(end))
                }
                StepState::Running | StepState::WaitingHuman => (minutes(3), None),
                StepState::Failed => (minutes(3), minutes(1)),
                _ => (None, None),
            };
            StepView {
                id: StepId::from(st.id.as_str()),
                kind: st.kind,
                state,
                detail: st.detail.clone(),
                started_at,
                ended_at,
            }
        })
        .collect()
}
