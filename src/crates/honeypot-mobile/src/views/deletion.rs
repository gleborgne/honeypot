//! Deleting a task: what would be lost is shown first, as on the PC, and only that is accepted.

use axum::http::StatusCode;
use honeypot_client::board::{RiskKind, WorkAtRisk};
use honeypot_core::TaskId;
use honeypot_i18n::{tr, trf, trn};
use honeypot_view::viewmodel::is_live;

use crate::dto::{DeleteTaskBody, DeletedView, DeletionView, LostWork};
use crate::paths::last_name;
use crate::pc::Pc;
use crate::refusal::{Answer, Refusal, is_code};

/// Lines of work at risk shown before "and N more".
const RISKS_SHOWN: usize = 5;
/// The code of the service: what would be lost is not what was shown.
const UNCONFIRMED: &str = "deletion_unconfirmed";

pub(crate) fn view(pc: &Pc<'_>, id: &TaskId) -> Answer<DeletionView> {
    let preview = pc.deletion_preview(id)?;
    let running = !preview.running.is_empty();
    let mut text = vec![tr("ui.delete_task.body")];
    if running {
        text.push(tr("ui.delete_task.running"));
    }
    if !preview.pull_requests.is_empty() {
        text.push(tr("ui.delete_task.pull_requests"));
    }
    let risks = &preview.at_risk;
    let more = risks.len().saturating_sub(RISKS_SHOWN);
    Ok(DeletionView {
        token: preview.token,
        running,
        title: trf(
            "ui.delete_task.title",
            &[("title", pc.board_task(id)?.title)],
        ),
        text,
        lost_title: (!risks.is_empty()).then(|| tr("ui.delete_task.lost")),
        lost: risks.iter().take(RISKS_SHOWN).map(lost).collect(),
        more: (more > 0).then(|| trn("ui.delete_task.more", more)),
        button: tr("ui.delete_task.confirm"),
    })
}

fn lost(work: &WorkAtRisk) -> LostWork {
    let count = work.count.unwrap_or(0);
    let (what, place, target) = match work.kind {
        RiskKind::UncommittedFiles => (
            trn("ui.delete_task.files", count),
            "ui.delete_task.in",
            last_name(&work.target),
        ),
        RiskKind::UnmergedCommits => (
            trn("ui.delete_task.commits", count),
            "ui.delete_task.on",
            work.target.as_str(),
        ),
        RiskKind::Unreadable => (
            tr("ui.delete_task.unreadable"),
            "ui.delete_task.in",
            last_name(&work.target),
        ),
    };
    LostWork {
        what,
        place: trf(
            place,
            &[("repo", work.repo.clone()), ("target", target.to_owned())],
        ),
    }
}

pub(crate) fn delete(pc: &Pc<'_>, id: &TaskId, body: &DeleteTaskBody) -> Answer<DeletedView> {
    let changed = || {
        let words = tr("ui.delete_task.changed");
        Refusal::said(StatusCode::CONFLICT, UNCONFIRMED, words)
    };
    // The token only covers the work at risk: agents started since were not shown.
    let running = pc.run(id)?.is_some_and(|run| is_live(run.status));
    if running && !body.running {
        return Err(changed());
    }
    let report =
        pc.delete_task(id, &body.token)
            .map_err(|error| match is_code(&error, UNCONFIRMED) {
                true => changed(),
                false => error.into(),
            })?;
    Ok(DeletedView {
        warning: (report.leftover).map(|_| tr("mobile_gateway.task.leftover")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_of_the_pc_is_only_named() {
        let work = |kind, target: &str| WorkAtRisk {
            repo: "app".into(),
            kind,
            target: target.into(),
            count: Some(2),
        };
        for kind in [RiskKind::UncommittedFiles, RiskKind::Unreadable] {
            let shown = lost(&work(kind, r"C:\Users\me\worktrees\front"));
            assert!(shown.place.contains("front"), "{}", shown.place);
            assert!(!shown.place.contains("Users"), "{}", shown.place);
        }
        let branch = lost(&work(RiskKind::UnmergedCommits, "hp/task/run"));
        assert!(branch.place.contains("hp/task/run"), "{}", branch.place);
    }
}
