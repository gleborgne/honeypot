//! Where the code of a task stands, and its two ways out: merged, or proposed as a pull request.
//! Apart from the page of the task: git takes its time to read every repository.

use axum::http::StatusCode;
use honeypot_client::{BeforeLeaving, ClientError, MergeOutcome, TaskPlace};
use honeypot_core::TaskId;
use honeypot_i18n::{tr, trf, trn};
use honeypot_view::delivery::{self, Way, WorkLine};
use honeypot_view::pull_request::{self, Known};

use crate::dto::{
    BranchesView, LeaveBody, LeaveView, LeaveWay, LeftView, WorkFactView, WorkLineView,
};
use crate::pc::Pc;
use crate::refusal::{Answer, Refusal};

pub(crate) fn branches(pc: &Pc<'_>, id: &TaskId) -> Answer<BranchesView> {
    let places = pc.places(id)?;
    let task = pc.board_task(id)?;
    let lines = delivery::work_lines(&places, task.glance.landed.as_deref());
    let several = lines.len() > 1;
    Ok(BranchesView {
        text: branches_text(&places),
        lines: lines
            .into_iter()
            .map(|line| line_view(line, several, &task.title))
            .collect(),
    })
}

fn line_view(line: WorkLine, several: bool, title: &str) -> WorkLineView {
    let ask = |way: Way| {
        let question = line.question(way);
        LeaveView {
            title: question.title,
            why: question.why,
            button: question.go,
            message: question.commits.then(|| title.to_owned()),
        }
    };
    WorkLineView {
        merge: line.merge.then(|| ask(Way::Merge)),
        propose: line.propose.then(|| ask(Way::PullRequest)),
        name: several.then(|| line.name.clone()),
        facts: (line.facts.iter())
            .map(|fact| WorkFactView {
                text: fact.text.clone(),
                settled: fact.settled,
            })
            .collect(),
        place: line.place,
        // The page opens it: nothing else than a site.
        pull_request: line.pull_request.filter(|url| url.starts_with("https://")),
        seen: line.revision,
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

/// What the phone shows after it: the work left, or the files that stop it.
pub(crate) fn leave(pc: &Pc<'_>, id: &TaskId, body: LeaveBody) -> Answer<LeftView> {
    let places = pc.places(id)?;
    let found = places.iter().find(|place| place.id == body.place);
    let found = found.and_then(|place| Some((place, place.git.as_ref()?)));
    let Some((place, git)) = found else {
        return Err(Refusal::conflict("state_changed"));
    };
    let line = delivery::line_of(place, git);
    let (offered, way) = match body.way {
        LeaveWay::Merge => (line.merge, Way::Merge),
        LeaveWay::PullRequest => (line.propose, Way::PullRequest),
    };
    // Files appeared, or went, since the sheet was read: it did not say they would be committed.
    if !offered || line.question(way).commits != body.message.is_some() {
        return Err(Refusal::conflict("state_changed"));
    }
    let before = BeforeLeaving {
        message: body.message,
        seen: Some(body.seen),
    };
    let main = git.main.clone().unwrap_or_default();
    match way {
        Way::Merge => match pc.merge_place(id, &place.id, &before).map_err(why)? {
            MergeOutcome::Conflict { files } => Ok(LeftView {
                text: trf("ui.thread.git.conflict.title", &[("main", main)]),
                solve: Some(delivery::solve_words(place, git, &files)),
            }),
            MergeOutcome::Merged { .. } | MergeOutcome::UpToDate => Ok(LeftView {
                text: trf("mobile_gateway.delivery.merged", &[("main", main)]),
                solve: None,
            }),
        },
        Way::PullRequest => {
            let task = pc.board_task(id)?;
            // Without its logbook, a pull request has its title all the same.
            let book = pc.logbook(id).unwrap_or_default();
            let language = pull_request::language(None);
            let text = pull_request::describe(&Known::of(&task, &book), None, &language);
            let proposal = text.proposal(before);
            pc.propose_place(id, &place.id, &proposal).map_err(why)?;
            Ok(LeftView {
                text: tr("mobile_gateway.delivery.proposed"),
                solve: None,
            })
        }
    }
}

/// With what the hook or the site said, when only they know why.
fn why(error: ClientError) -> Refusal {
    const SAID_THERE: [&str; 5] = [
        "commit_refused",
        "push_rejected",
        "push_failed",
        "pull_request_failed",
        "pull_request_unavailable",
    ];
    match &error {
        ClientError::Api { code, .. } if code == "work_changed" => {
            Refusal::conflict("state_changed")
        }
        ClientError::Api { code, message } if SAID_THERE.contains(&code.as_str()) => {
            let whole = [error.to_string(), message.trim().to_owned()].join("\n");
            Refusal::said(StatusCode::CONFLICT, code, whole)
        }
        _ => error.into(),
    }
}
