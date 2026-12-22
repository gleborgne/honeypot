//! Checkpoints: their names, and what going back to one undoes.

use honeypot_client::*;
use honeypot_core::StepState;
use honeypot_i18n::{tr, trf, trn};

pub fn checkpoint_label(label: &CheckpointLabel) -> String {
    match label {
        CheckpointLabel::AfterStep(step) => {
            trf("ui.checkpoint.after_step", &[("step", step.to_string())]).to_string()
        }
        CheckpointLabel::BeforeStep(step) => {
            trf("ui.checkpoint.before_step", &[("step", step.to_string())]).to_string()
        }
        CheckpointLabel::AgentFinished(agent) => {
            trf("ui.checkpoint.agent_finished", &[("agent", agent.clone())]).to_string()
        }
        CheckpointLabel::TestsGreen => tr("ui.checkpoint.tests_green"),
    }
}

/// What going back to a checkpoint undoes: `(steps, files)`, each `None` when it cannot be known.
pub fn rewind_cost(
    label: &CheckpointLabel,
    steps: &[StepView],
    entries: &[LogEntry],
) -> (Option<usize>, Option<usize>) {
    let first = match label {
        CheckpointLabel::AfterStep(step) => steps.iter().position(|s| &s.id == step).map(|i| i + 1),
        CheckpointLabel::BeforeStep(step) => steps.iter().position(|s| &s.id == step),
        CheckpointLabel::AgentFinished(_) | CheckpointLabel::TestsGreen => None,
    };
    let Some(first) = first else {
        return (None, None);
    };
    let undone: Vec<&str> = steps[first.min(steps.len())..]
        .iter()
        .filter(|s| s.state != StepState::Queued || s.started_at.is_some())
        .map(|s| s.id.as_str())
        .collect();
    // The log tells files only when its lines carry their step.
    let files = entries.iter().any(|e| e.step.is_some()).then(|| {
        let mut files: Vec<&str> = Vec::new();
        for entry in entries {
            if let (Some(step), LogFact::Wrote(path)) = (&entry.step, &entry.fact)
                && undone.contains(&step.as_str())
            {
                let path = path.split("  ").next().unwrap_or(path);
                if !files.contains(&path) {
                    files.push(path);
                }
            }
        }
        files.len()
    });
    (Some(undone.len()), files)
}

/// "Revenir ici · annule 3 étapes, 7 fichiers", leaving out what cannot be known.
pub fn rewind_text(steps: Option<usize>, files: Option<usize>) -> String {
    match rewind_undoes(steps, files) {
        Some(what) => trf("ui.calm.rewind.undoes", &[("what", what)]).to_string(),
        None => tr("ui.calm.rewind.here"),
    }
}

/// "annule 3 étapes, 7 fichiers"; `None` when nothing is known.
pub fn rewind_undoes(steps: Option<usize>, files: Option<usize>) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(n) = steps.filter(|n| *n > 0) {
        parts.push(
            trn(
                if n == 1 {
                    "ui.calm.rewind.steps.one"
                } else {
                    "ui.calm.rewind.steps.other"
                },
                n,
            )
            .to_string(),
        );
    }
    if let Some(n) = files.filter(|n| *n > 0) {
        parts.push(
            trn(
                if n == 1 {
                    "ui.calm.rewind.files.one"
                } else {
                    "ui.calm.rewind.files.other"
                },
                n,
            )
            .to_string(),
        );
    }
    (!parts.is_empty()).then(|| parts.join(", "))
}

#[cfg(test)]
mod tests;
