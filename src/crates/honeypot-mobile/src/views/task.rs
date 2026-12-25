//! One task: where it stands, its documents, its changes, and what the human does to its run.

use honeypot_client::board::BoardTask;
use honeypot_client::{
    ControlAction, DiffData, DiffKind, ExecutionView, Proof, TaskPlace, description,
};
use honeypot_core::plan::{PlanStatus, PlanStep};
use honeypot_core::{ExecutionStatus, StepState as RunStep, TaskId};
use honeypot_i18n::{tr, trf, trn};
use honeypot_view::thread::agent_groups;
use honeypot_view::viewmodel::{can_cancel_execution, is_live, proof_text, step_meta};

use super::board::{done_of, project_of, request_of, row_of};
use crate::caller::{Pc, is_name};
use crate::dto::{
    AgentLine, BranchesView, ControlBody, ControlKind, Criterion, DiffFileView, DiffLineKind,
    DiffLineView, DiffView, DocumentLink, DocumentView, StepRow, StepState, TaskView,
};
use crate::paths::without_folders;
use crate::refusal::{Answer, Refusal};

/// The lines of a diff a phone is given, all files together.
pub(super) const DIFF_LINES: usize = 3_000;
/// A line of a minified file says nothing to anybody.
const LINE_CHARS: usize = 500;

pub(crate) fn view(pc: &Pc<'_>, id: &TaskId) -> Answer<TaskView> {
    let row = row_of(pc, id)?.ok_or_else(Refusal::not_found)?;
    let fields = pc.task_fields(id)?;
    let thread = pc.thread(id)?;
    let run = pc.run(id)?;
    let status = run.as_ref().map(|run| run.status);
    let agents: Vec<AgentLine> = agent_groups(&pc.task_agents(id)?, &thread, pc.now)
        .into_iter()
        .flat_map(|group| group.rows)
        .filter(|agent| agent.is_live())
        .map(|agent| AgentLine {
            doing: without_folders(match agent.facts.doing.first() {
                Some(doing) => &doing.text,
                None => &agent.line,
            }),
            name: agent.title,
            since: agent.age,
        })
        .collect();
    let task = &row.task;
    Ok(TaskView {
        id: id.to_string(),
        title: task.title.clone(),
        project: project_of(task),
        project_id: task.project().map(ToString::to_string),
        execution: run.as_ref().map(|run| run.id.to_string()),
        state: match (task.agents, row.decision.is_some()) {
            (n, false) if n > 0 => trn("mobile_gateway.task.agents", n),
            _ => without_folders(&row.sentence),
        },
        done: done_of(&row),
        progress: progress(task),
        steps: steps(task, run.as_ref()),
        agents,
        documents: (task.document_names.iter())
            .filter(|document| is_name(&document.name))
            .map(|document| DocumentLink {
                name: document.name.clone(),
                title: document.title.clone(),
            })
            .collect(),
        description: phone_images(id, &fields.description),
        request: request_of(&row),
        can_write: thread.can_write(),
        can_start: can_start(task, status),
        can_pause: status.is_some_and(|status| allows(ControlKind::Pause, status)),
        can_resume: status.is_some_and(|status| allows(ControlKind::Resume, status)),
        can_cancel: status.is_some_and(|status| allows(ControlKind::Cancel, status)),
    })
}

/// Apart from [`view`]: git takes its time to read every repository, and the rest does not wait.
pub(crate) fn branches(pc: &Pc<'_>, id: &TaskId) -> Answer<BranchesView> {
    Ok(BranchesView {
        text: branches_text(&pc.places(id)?),
    })
}

pub(super) fn can_start(task: &BoardTask, status: Option<ExecutionStatus>) -> bool {
    let over = status.is_none_or(|s| !is_live(s) && s != ExecutionStatus::Interrupted);
    over && task.closed_at.is_none() && task.project().is_some()
}

fn allows(action: ControlKind, status: ExecutionStatus) -> bool {
    use ExecutionStatus::*;
    match action {
        ControlKind::Pause => matches!(status, Running | WaitingAnswer | WaitingReview),
        ControlKind::Resume => matches!(status, Paused | Interrupted | PausedQuota),
        ControlKind::Cancel => can_cancel_execution(status),
    }
}

pub(crate) fn control(pc: &Pc<'_>, id: &TaskId, body: &ControlBody) -> Answer<()> {
    let action = body.action;
    let run = pc.run(id)?.ok_or_else(Refusal::not_found)?;
    // The button was pressed for the run on the screen, not for the one that took its place.
    if body.execution.as_deref() != Some(run.id.as_str()) || !allows(action, run.status) {
        return Err(Refusal::conflict("state_changed"));
    }
    if action == ControlKind::Cancel && !body.confirmed {
        return Err(Refusal::conflict("confirmation_required"));
    }
    match action {
        ControlKind::Pause => pc.control(&run.id, ControlAction::Pause)?,
        ControlKind::Resume => pc.control(&run.id, ControlAction::Resume)?,
        ControlKind::Cancel => pc.cancel_execution(&run.id)?,
    }
    Ok(())
}

pub(crate) fn document(pc: &Pc<'_>, id: &TaskId, name: &str) -> Answer<DocumentView> {
    let document = pc.document(id, name)?;
    Ok(DocumentView {
        title: document.summary.title,
        text: phone_images(id, &document.text),
    })
}

pub(crate) fn diff(pc: &Pc<'_>, id: &TaskId) -> Answer<DiffView> {
    let run = pc.run(id)?.ok_or_else(Refusal::not_found)?;
    Ok(cut_diff(pc.diff(&run.id)?, DIFF_LINES))
}

pub(super) fn cut_diff(diff: DiffData, mut room: usize) -> DiffView {
    let mut cut = false;
    let files = (diff.files.into_iter())
        .map(|file| {
            let all = file.lines.len();
            let lines: Vec<DiffLineView> = (file.lines.into_iter().take(room))
                .map(|line| DiffLineView {
                    kind: match line.kind {
                        DiffKind::Context => DiffLineKind::Context,
                        DiffKind::Added => DiffLineKind::Added,
                        DiffKind::Removed => DiffLineKind::Removed,
                        DiffKind::Hunk => DiffLineKind::Hunk,
                    },
                    text: match line.text.char_indices().nth(LINE_CHARS) {
                        Some((end, _)) => {
                            cut = true;
                            format!("{}…", &line.text[..end])
                        }
                        None => line.text,
                    },
                })
                .collect();
            room -= lines.len();
            cut |= lines.len() < all;
            DiffFileView {
                path: if file.repo.is_empty() {
                    file.path
                } else {
                    format!("{}/{}", file.repo, file.path)
                },
                added: file.added,
                removed: file.removed,
                lines,
            }
        })
        .collect();
    DiffView {
        files,
        cut,
        seen: None,
    }
}

/// "9 points of 14, now: images".
fn progress(task: &BoardTask) -> String {
    let Some(progress) = task.progress.as_ref().filter(|p| p.total > 0) else {
        return String::new();
    };
    let args = [
        ("done", progress.done.to_string()),
        ("total", progress.total.to_string()),
        ("now", progress.current.clone().unwrap_or_default()),
    ];
    match progress.current {
        Some(_) => trf("mobile_gateway.task.progress_now", &args),
        None => trf("mobile_gateway.task.progress", &args),
    }
}

fn steps(task: &BoardTask, run: Option<&ExecutionView>) -> Vec<StepRow> {
    let planned = task.progress.iter().flat_map(|progress| &progress.steps);
    let planned: Vec<StepRow> = planned.map(planned_step).collect();
    if !planned.is_empty() {
        return planned;
    }
    let steps = run.iter().flat_map(|run| &run.steps);
    steps
        .map(|step| StepRow {
            title: step.id.to_string(),
            detail: step_meta(step),
            state: match step.state {
                RunStep::Succeeded | RunStep::Skipped => StepState::Done,
                RunStep::Running | RunStep::WaitingHuman => StepState::Running,
                RunStep::Queued => StepState::Todo,
                RunStep::Failed => StepState::Failed,
            },
        })
        .collect()
}

fn planned_step(step: &PlanStep) -> StepRow {
    StepRow {
        title: step.title.clone(),
        detail: String::new(),
        state: match step.status {
            PlanStatus::Pending => StepState::Todo,
            PlanStatus::InProgress => StepState::Running,
            PlanStatus::Completed => StepState::Done,
        },
    }
}

/// "3 branches, 5 files not committed. To push or merge them, use the PC."
fn branches_text(places: &[TaskPlace]) -> String {
    let git: Vec<_> = places
        .iter()
        .filter_map(|place| place.git.as_ref())
        .collect();
    let branches = git.iter().filter(|g| g.branch.is_some()).count();
    let files: usize = git.iter().map(|g| g.files.len()).sum();
    if branches == 0 {
        return String::new();
    }
    let mut counts = trn("mobile_gateway.task.branches", branches);
    if files > 0 {
        counts = format!("{counts}, {}", trn("mobile_gateway.task.files", files));
    }
    trf("mobile_gateway.task.on_pc", &[("counts", counts)])
}

/// The images of a description live next to the task: the phone reads them at its own address.
pub(super) fn phone_images(task: &TaskId, text: &str) -> String {
    let link = format!("]({}", description::ATTACHMENTS_DIR);
    text.replace(&link, &format!("](/api/images/task/{task}/"))
}

pub(super) fn criterion(text: &str, proof: &Proof) -> Criterion {
    Criterion {
        text: text.to_owned(),
        met: match proof {
            Proof::NotMet(_) => Some(false),
            Proof::ToVerify => None,
            Proof::VerifiedBy(_) | Proof::AutoTest(_) => Some(true),
        },
        proof: match proof {
            Proof::ToVerify => tr("mobile_gateway.not_checked"),
            _ => proof_text(proof),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_client::{DiffFile, DiffLine};

    #[test]
    fn a_long_diff_is_cut_and_says_so() {
        let line = |text: &str| DiffLine {
            kind: DiffKind::Added,
            old_no: None,
            new_no: None,
            text: text.into(),
        };
        let file = |lines: usize| DiffFile {
            repo: "site".into(),
            path: "a.rs".into(),
            added: lines as u32,
            removed: 0,
            lines: vec![line("x"); lines],
        };
        let files = vec![file(3), file(3)];
        let whole = cut_diff(
            DiffData {
                files: files.clone(),
            },
            6,
        );
        assert!(!whole.cut);
        assert_eq!(whole.files[0].path, "site/a.rs");
        let short = cut_diff(DiffData { files }, 4);
        assert!(short.cut);
        assert_eq!(
            (short.files[0].lines.len(), short.files[1].lines.len()),
            (3, 1)
        );
        let mut wide = file(1);
        wide.lines[0].text = "é".repeat(LINE_CHARS + 1);
        let shown = cut_diff(DiffData { files: vec![wide] }, 4);
        assert!(shown.cut && shown.files[0].lines[0].text.ends_with('…'));
    }

    #[test]
    fn the_images_of_a_description_come_from_the_gateway() {
        assert_eq!(
            phone_images(
                &"t-1".into(),
                "See ![capture 1](attachments/capture-1.png)."
            ),
            "See ![capture 1](/api/images/task/t-1/capture-1.png)."
        );
    }

    #[test]
    fn a_run_is_only_asked_what_it_can_do() {
        use ExecutionStatus::*;
        for (status, actions) in [
            (Running, [true, false, true]),
            (Paused, [false, true, true]),
            (Interrupted, [false, true, true]),
            (Succeeded, [false, false, false]),
        ] {
            let all = [ControlKind::Pause, ControlKind::Resume, ControlKind::Cancel];
            assert_eq!(
                all.map(|action| allows(action, status)),
                actions,
                "{status:?}"
            );
        }
    }
}
