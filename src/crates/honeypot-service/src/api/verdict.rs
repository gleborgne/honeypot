//! What the reviewer agent said about the work a review gate shows.

use std::path::Path;

use honeypot_core::projection::ExecutionState;
use honeypot_engine::tools::{Verdict, VerdictRecord};

/// The latest verdict of the run, read from its artifacts folder. `None` when no agent gave one,
/// and when an agent worked after an approval: that approval was about another version of the
/// code. A request for changes stays until a new verdict replaces it.
pub(super) fn of_run(state: &ExecutionState, artifacts: &Path) -> Option<VerdictRecord> {
    let last = state
        .artifacts
        .iter()
        .filter(|a| a.name == "verdict" || a.name.ends_with("/verdict"))
        .max_by_key(|a| a.seq)?;
    let text = std::fs::read_to_string(artifacts.join(&last.name)).ok()?;
    let record: VerdictRecord = serde_json::from_str(&text).ok()?;
    let worked_after = state.agents.values().any(|agent| {
        state
            .steps
            .get(&agent.step)
            .and_then(|step| step.started_at)
            .is_some_and(|started| started > last.written_at)
    });
    match record.verdict {
        Verdict::Approved if worked_after => None,
        _ => Some(record),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_core::projection::{AgentPulse, AgentTrack, ArtifactRecord, StepRecord};
    use honeypot_core::{AgentRole, AgentRunStatus, StepId, StepState};
    use jiff::Timestamp;

    fn at(second: i64) -> Timestamp {
        Timestamp::from_second(second).unwrap()
    }

    fn verdict_at(state: &mut ExecutionState, second: i64, name: &str) {
        state.artifacts.push(ArtifactRecord {
            step: StepId::from("review"),
            name: name.into(),
            seq: second.unsigned_abs(),
            written_at: at(second),
        });
    }

    fn agent_step_at(state: &mut ExecutionState, id: &str, second: i64) {
        let step = StepRecord {
            state: StepState::Succeeded,
            reason: None,
            updated_at: at(second),
            started_at: Some(at(second)),
            ended_at: None,
        };
        state.steps.insert(StepId::from(id), step);
        let agent = AgentTrack {
            step: StepId::from(id),
            name: "dev".into(),
            label: None,
            role: AgentRole::StepAgent,
            repo: None,
            parent: None,
            worktree: None,
            worker: false,
            harness: None,
            status: AgentRunStatus::Succeeded,
            progress: None,
            earlier_plan: None,
            pulse: AgentPulse::default(),
        };
        state.agents.insert(format!("{id}-1"), agent);
    }

    fn write(dir: &Path, name: &str, verdict: &str) {
        let file = dir.join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let json = format!(
            r#"{{"verdict":"{verdict}","points":["p"],"agent":"rev","step":"review","step_local":"review"}}"#
        );
        std::fs::write(file, json).unwrap();
    }

    #[test]
    fn an_approval_is_dropped_when_an_agent_worked_after_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = ExecutionState::default();
        assert_eq!(of_run(&state, dir.path()), None);

        agent_step_at(&mut state, "review", 10);
        verdict_at(&mut state, 20, "verdict");
        write(dir.path(), "verdict", "approved");
        assert!(of_run(&state, dir.path()).is_some());

        agent_step_at(&mut state, "fix", 30);
        assert_eq!(of_run(&state, dir.path()), None);

        // A request for changes stays: no agent said that it was handled.
        write(dir.path(), "verdict", "changes_requested");
        assert!(of_run(&state, dir.path()).is_some());
    }

    #[test]
    fn the_latest_verdict_counts_in_a_nested_recipe_too() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = ExecutionState::default();
        verdict_at(&mut state, 20, "sub/verdict");
        verdict_at(&mut state, 10, "verdict");
        write(dir.path(), "verdict", "approved");
        write(dir.path(), "sub/verdict", "changes_requested");
        let found = of_run(&state, dir.path()).unwrap();
        assert_eq!(found.verdict, Verdict::ChangesRequested);
        assert_eq!(found.points, ["p"]);
    }
}
