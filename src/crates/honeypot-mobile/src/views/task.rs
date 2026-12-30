//! One task: where it stands, its documents, its changes, and what the human does to its run.

use honeypot_client::board::BoardTask;
use honeypot_client::{ControlAction, DiffData, DiffKind, Proof, TaskPlace, api, description};
use honeypot_core::projection::ResultTarget;
use honeypot_core::{ExecutionId, ExecutionStatus, TaskId};
use honeypot_i18n::{tr, trf, trn};
use honeypot_view::row_actions::launch_blocker;
use honeypot_view::thread::{Page, Waits};
use honeypot_view::viewmodel::{
    can_cancel_execution, can_start as can_start_run, is_live, proof_text,
};

use super::board::project_of;
use super::glance;
use super::logbook::{self, Known};
use super::same_question;
use crate::caller::{Pc, is_name};
use crate::dto::{
    AskView, BranchesView, ControlBody, ControlKind, Criterion, DiffFileView, DiffLineKind,
    DiffLineView, DiffView, DocumentLink, TaskView,
};
use crate::refusal::{Answer, Refusal};

/// The lines of a diff a phone is given, all files together.
pub(super) const DIFF_LINES: usize = 3_000;
/// A line of a minified file says nothing to anybody.
const LINE_CHARS: usize = 500;

pub(crate) fn view(pc: &Pc<'_>, id: &TaskId) -> Answer<TaskView> {
    let known = Known::of(pc, id)?;
    known.page(pc, id, |page, waits| shown(pc, &known, page, waits))
}

fn shown(pc: &Pc<'_>, known: &Known, page: &Page<'_>, waits: &Waits) -> Answer<TaskView> {
    let (row, scene) = (page.row, page.scene);
    let task = &row.task;
    let id = &task.id;
    let fields = pc.task_fields(id)?;
    let run = pc.run(id)?;
    let status = run.as_ref().map(|run| run.status);
    let standing = logbook::standing_view(pc, page, &known.names())?;
    // Once the task is over, `standing` says what was done.
    let over = task.closed_at.is_some() || task.status.is_some_and(api::is_final);
    let failed = status == Some(ExecutionStatus::Failed);
    let stopped = failed || status.is_some_and(|status| !is_live(status)) && !over;
    let result = match stopped {
        true => logbook::report_view(pc, &result_of(id, None))?,
        false => None,
    };
    let request_standing = honeypot_view::thread::request_standing::request_standing(page, waits);
    let agent_steps = task
        .glance
        .plans
        .iter()
        .any(|plan| plan.kind == honeypot_core::projection::PlanKind::Agent);
    let steps = if request_standing.is_some() && agent_steps {
        Vec::new()
    } else {
        super::steps::of(task, run.as_ref())
    };
    let asked_too = |ask: &AskView| {
        let twin = |text: &str| same_question::in_conversation(&known.thread, text);
        let mut requests = logbook::questions(waits).filter_map(|card| twin(&card.text));
        requests.any(|request| request.as_str() == ask.card.id)
    };
    let visit = pc.visit().ok().flatten();
    let since = honeypot_view::board::resume::baseline(row, visit.as_ref());
    let summary = honeypot_view::board::resume::resume(row, since);
    let detail =
        honeypot_view::board::recap_lines(task, &honeypot_view::board::sentence(row, scene));
    Ok(TaskView {
        summary_details: detail
            .into_iter()
            .map(|line| (line.lead, crate::paths::without_folders(&line.text)))
            .collect(),
        summary_through: summary.through.to_string(),
        summary_changes: summary
            .changes
            .iter()
            .map(|line| crate::paths::without_folders(line))
            .collect(),
        id: id.to_string(),
        title: task.title.clone(),
        project: project_of(task),
        project_id: task.project().map(ToString::to_string),
        execution: run.as_ref().map(|run| run.id.to_string()),
        ask: glance::ask_view(pc, row, scene)?.filter(|ask| !asked_too(ask)),
        credit: super::credit::of_task(pc, row),
        questions: (logbook::questions(waits).map(logbook::question_view)).collect(),
        circles: glance::circles_view(row, scene),
        stands: glance::stands_view(pc, row, scene),
        request_standing: request_standing.map(Into::into),
        standing,
        result,
        latest_report: logbook::latest_report(pc, page)?,
        agent_review: super::agent_review::entry(pc, task, scene.inbox)?,
        team: super::team::entry(pc, task)?,
        logbook: logbook::logbook_view(page),
        agents: glance::agent_lines(row, scene),
        crew: super::agents::crew(known, row, scene),
        now: super::steps::now(&steps),
        steps,
        documents: (task.document_names.iter())
            .filter(|document| is_name(&document.name))
            .map(|document| DocumentLink {
                name: document.name.clone(),
                title: document.title.clone(),
            })
            .collect(),
        points: super::points::entry(task),
        description: phone_images(id, &fields.description),
        can_write: known.thread.can_write(),
        accepts_images: super::thread::listener(pc, &known.thread, &known.runs).1,
        can_start: can_start(task, status),
        can_add_agent: can_add_agent(task),
        can_pause: status.is_some_and(|status| allows(ControlKind::Pause, status)),
        can_resume: status.is_some_and(|status| allows(ControlKind::Resume, status)),
        can_cancel: status.is_some_and(|status| allows(ControlKind::Cancel, status)),
        can_close: task.closed_at.is_none()
            && status.is_some_and(|status| allows(ControlKind::Close, status)),
        can_end_and_close: task.closed_at.is_none()
            && status.is_some_and(|status| allows(ControlKind::EndAndClose, status)),
        shelf: super::shelf::view(row, pc.now),
    })
}

/// Apart from [`view`]: git takes its time to read every repository, and the rest does not wait.
pub(crate) fn branches(pc: &Pc<'_>, id: &TaskId) -> Answer<BranchesView> {
    Ok(BranchesView {
        text: branches_text(&pc.places(id)?),
    })
}

pub(super) fn can_start(task: &BoardTask, status: Option<ExecutionStatus>) -> bool {
    can_start_run(status) && can_add_agent(task)
}

/// Like the "+" of the agents on the PC.
pub(super) fn can_add_agent(task: &BoardTask) -> bool {
    launch_blocker(task).is_none() && task.project().is_some()
}

/// A run that waits for credit is not paused: asking it to go on does nothing. It is tried again
/// through `credit::go_on`.
pub(super) fn allows(action: ControlKind, status: ExecutionStatus) -> bool {
    use ExecutionStatus::*;
    match action {
        ControlKind::Pause => matches!(status, Running | WaitingAnswer | WaitingReview),
        ControlKind::Resume => matches!(status, Paused | Interrupted),
        ControlKind::Cancel => can_cancel_execution(status),
        ControlKind::Close => api::is_final(status),
        ControlKind::EndAndClose => is_live(status),
    }
}

pub(crate) fn control(pc: &Pc<'_>, id: &TaskId, body: &ControlBody) -> Answer<()> {
    let action = body.action;
    let run = pc.run(id)?.ok_or_else(Refusal::not_found)?;
    // The button was pressed for the run on the screen, not for the one that took its place.
    if body.execution.as_deref() != Some(run.id.as_str()) || !allows(action, run.status) {
        return Err(Refusal::conflict("state_changed"));
    }
    if !matches!(action, ControlKind::Pause | ControlKind::Resume) && !body.confirmed {
        return Err(Refusal::conflict("confirmation_required"));
    }
    match action {
        ControlKind::Pause => pc.control(&run.id, ControlAction::Pause)?,
        ControlKind::Resume => pc.control(&run.id, ControlAction::Resume)?,
        ControlKind::Cancel => pc.cancel_execution(&run.id)?,
        ControlKind::Close => close(pc, id)?,
        ControlKind::EndAndClose => {
            // Comes back once the run is over.
            pc.cancel_execution(&run.id)?;
            close(pc, id)?;
        }
    }
    Ok(())
}

/// The service finds the task by its id: one without a project closes too.
fn close(pc: &Pc<'_>, id: &TaskId) -> Answer<()> {
    let project = pc.board_task(id)?.project().cloned();
    pc.close_task(&project.unwrap_or_else(|| "".into()), id)?;
    Ok(())
}

pub(super) fn result_of(id: &TaskId, execution: Option<ExecutionId>) -> ResultTarget {
    ResultTarget {
        task: id.clone(),
        execution,
        version: None,
    }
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
            (Running, [true, false, true, false, true]),
            (Paused, [false, true, true, false, true]),
            (Interrupted, [false, true, true, true, false]),
            (PausedQuota, [false, false, true, false, true]),
            (Succeeded, [false, false, false, true, false]),
            (Failed, [false, false, false, true, false]),
            (WaitingReview, [true, false, true, false, true]),
        ] {
            let all = [
                ControlKind::Pause,
                ControlKind::Resume,
                ControlKind::Cancel,
                ControlKind::Close,
                ControlKind::EndAndClose,
            ];
            assert_eq!(
                all.map(|action| allows(action, status)),
                actions,
                "{status:?}"
            );
        }
    }
}
