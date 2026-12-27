//! The steps of a task: those its agents planned, else those of its recipe.

use honeypot_client::board::BoardTask;
use honeypot_client::{ExecutionView, StepView};
use honeypot_core::plan::{PlanStatus, PlanStep};
use honeypot_core::{ExecutionStatus, StepState as RunStep};
use honeypot_view::board::at_work;
use honeypot_view::viewmodel::step_meta;

use crate::dto::{StepRow, StepState};

pub(super) fn of(task: &BoardTask, run: Option<&ExecutionView>) -> Vec<StepRow> {
    let started = started(run.map(|run| run.status), at_work(task) > 0);
    let planned = task.progress.iter().flat_map(|progress| &progress.steps);
    let planned: Vec<StepRow> = planned.map(|step| planned_step(step, started)).collect();
    if !planned.is_empty() {
        return planned;
    }
    let steps = run.iter().flat_map(|run| &run.steps);
    steps.map(|step| recipe_step(step, started)).collect()
}

/// What became of a step that was started and is not done, from what became of the run.
fn started(run: Option<ExecutionStatus>, works: bool) -> StepState {
    use ExecutionStatus::*;
    match run {
        _ if works => StepState::Running,
        Some(WaitingAnswer | WaitingReview) => StepState::Waiting,
        Some(Failed) => StepState::Failed,
        Some(Interrupted | Paused | PausedQuota | Cancelled) => StepState::Stopped,
        _ => StepState::Running,
    }
}

/// The name of a step in the recipe is one for the YAML: what the step is comes first.
fn recipe_step(step: &StepView, started: StepState) -> StepRow {
    let name = step.id.to_string().replace(['-', '_'], " ");
    StepRow {
        title: upper_first(&step_meta(step)),
        detail: upper_first(&name),
        state: match step.state {
            RunStep::Succeeded | RunStep::Skipped => StepState::Done,
            RunStep::WaitingHuman => StepState::Waiting,
            // The run may wait for another of its steps: this one goes on.
            RunStep::Running if started == StepState::Waiting => StepState::Running,
            RunStep::Running => started,
            RunStep::Queued => StepState::Todo,
            RunStep::Failed => StepState::Failed,
        },
    }
}

fn planned_step(step: &PlanStep, started: StepState) -> StepRow {
    StepRow {
        title: step.title.clone(),
        detail: String::new(),
        state: match step.status {
            PlanStatus::Pending => StepState::Todo,
            PlanStatus::InProgress => started,
            PlanStatus::Completed => StepState::Done,
        },
    }
}

fn upper_first(text: &str) -> String {
    let mut chars = text.chars();
    let first = chars.next().into_iter().flat_map(char::to_uppercase);
    first.chain(chars).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_client::StepKind;
    use honeypot_i18n::use_locale_here;

    fn step(state: RunStep) -> StepView {
        StepView {
            id: "human_review".into(),
            kind: StepKind::HumanGate,
            state,
            detail: "review".into(),
            started_at: None,
            ended_at: None,
        }
    }

    #[test]
    fn a_step_that_waits_for_the_human_or_failed_does_not_run() {
        let state = |step_is, run| recipe_step(&step(step_is), started(Some(run), false)).state;
        use ExecutionStatus::*;
        for (step, run, shown) in [
            (RunStep::WaitingHuman, WaitingReview, StepState::Waiting),
            (RunStep::WaitingHuman, Running, StepState::Waiting),
            (RunStep::Failed, Running, StepState::Failed),
            (RunStep::Running, Running, StepState::Running),
            (RunStep::Running, WaitingAnswer, StepState::Running),
            (RunStep::Running, Failed, StepState::Failed),
            (RunStep::Running, Interrupted, StepState::Stopped),
            (RunStep::Queued, Running, StepState::Todo),
        ] {
            assert_eq!(state(step, run), shown, "{step:?} in {run:?}");
        }
        assert_eq!(started(Some(WaitingAnswer), true), StepState::Running);
        assert_eq!(started(Some(WaitingAnswer), false), StepState::Waiting);
    }

    #[test]
    fn a_step_of_the_recipe_has_a_name_to_read() {
        let _speak = use_locale_here("fr");
        let row = recipe_step(&step(RunStep::Queued), StepState::Running);
        assert!(row.title.contains("relecture"), "{}", row.title);
        assert_eq!(row.detail, "Human review");
    }
}
