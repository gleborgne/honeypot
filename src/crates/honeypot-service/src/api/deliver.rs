//! What the human does with the finished work of a place: merge it into the main branch, or
//! propose it on the site of the repository. Both first commit what is not, when they say so.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::time::SystemTime;

use axum::Json;
use axum::extract::{Path, State};
use honeypot_core::{Actor, Delivery, WorkDelivered};
use honeypot_git::{Merge, Repo, WorkState};
use honeypot_workspace::actions::{PrRequest, RemoteAction};
use honeypot_workspace::places::Place;
use serde::{Deserialize, Serialize};

use super::config::blocking;
use super::places::{
    PlacePath, action_error, agents_in, changed, find_place, git_error, open_repo, record_of,
};
use super::{ApiJson, task_id};
use crate::AppState;
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

#[derive(Deserialize)]
pub struct MergeBody {
    #[serde(flatten)]
    before: Before,
}

#[derive(Deserialize)]
pub struct PullRequestBody {
    title: String,
    #[serde(default)]
    body: String,
    #[serde(flatten)]
    before: Before,
}

/// What comes before the work leaves its branch.
#[derive(Deserialize)]
struct Before {
    /// Commits every file first, under this message. Absent: nothing is committed.
    #[serde(default)]
    message: Option<String>,
    /// The `revision` the human looked at: refused when the code is another one.
    #[serde(default)]
    seen: Option<String>,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MergeView {
    UpToDate,
    Merged { commit: String },
    Conflict { files: Vec<String> },
}

#[derive(Serialize)]
pub struct PullRequestView {
    url: String,
}

/// Changes as soon as the code of the place does: its commits, or a file not committed.
pub(super) fn revision(repo: &Repo, state: &WorkState) -> String {
    let mut hash = DefaultHasher::new();
    repo.head().ok().flatten().hash(&mut hash);
    state.branch.hash(&mut hash);
    for file in &state.files {
        (&file.path, file.added, file.removed).hash(&mut hash);
        let on_disk = std::fs::metadata(repo.root().join(&file.path)).ok();
        let written = on_disk.as_ref().and_then(|m| m.modified().ok());
        let written = written.and_then(|at| at.duration_since(SystemTime::UNIX_EPOCH).ok());
        (on_disk.map(|m| m.len()), written).hash(&mut hash);
    }
    format!("{:016x}", hash.finish())
}

/// Whether a pull request may be opened from here. Starts no program.
pub(super) fn can_propose(core: &Core, place: &Place) -> bool {
    let lack = core
        .git_host
        .lacks(RemoteAction::PullRequest, &place.dir, false);
    lack.is_none()
}

impl Before {
    fn prepare(&self, core: &Core, path: &PlacePath, place: &Place, repo: &Repo) -> ApiResult<()> {
        let refused = |e| action_error(&place.shown_dir(), e);
        if let Some(seen) = &self.seen {
            let state = repo.work_state().map_err(git_error)?;
            if *seen != revision(repo, &state) {
                let why = "the code changed since it was looked at";
                return Err(ApiError::conflict("work_changed", why));
            }
        }
        let Some(message) = &self.message else {
            return Ok(());
        };
        // An agent in the middle of its work: half a change would leave under this message.
        let record = record_of(core, &task_id(path.task.clone()))?;
        if !agents_in(core, &record, place).is_empty() {
            return Err(ApiError::conflict(
                "agents_at_work",
                "an agent is still working in this folder",
            ));
        }
        repo.commit_all(message).map_err(refused)
    }
}

/// `POST /tasks/{t}/places/{p}/merge`.
pub async fn merge(
    State(state): State<AppState>,
    Path(path): Path<PlacePath>,
    ApiJson(body): ApiJson<MergeBody>,
) -> ApiResult<Json<MergeView>> {
    let task = task_id(path.task.clone());
    let of = task.clone();
    let done = blocking(&state, move |core| {
        let place = find_place(core, &task, &path.place)?;
        let merged = open_repo(&place).and_then(|repo| {
            body.before.prepare(core, &path, &place, &repo)?;
            let state = repo.work_state().map_err(git_error)?;
            let refused = |e| action_error(&place.shown_dir(), e);
            let done = repo.merge_into_main().map_err(refused)?;
            if let (Merge::Merged { .. }, Some(branch), Some(into)) =
                (&done, state.branch, state.main)
                && let Some(commit) = repo.head().map_err(git_error)?
            {
                let how = Delivery::Merged { into, commit };
                crate::delivered::write(core, &task, by_human(&place, branch, how));
            }
            Ok(done)
        });
        changed(core, &task);
        merged
    });
    let done = done.await;
    crate::file_count::recount(&state.core, &of);
    Ok(Json(match done? {
        Merge::UpToDate => MergeView::UpToDate,
        Merge::Merged { commit } => MergeView::Merged { commit },
        Merge::Conflict { files } => MergeView::Conflict { files },
    }))
}

fn by_human(place: &Place, branch: String, how: Delivery) -> WorkDelivered {
    WorkDelivered {
        place: place.name.clone(),
        branch,
        how,
        by: Some(Actor::Human),
    }
}

/// `POST /tasks/{t}/places/{p}/pull-request`: pushes the branch, then opens a pull request. One
/// already open for the branch is given back: the push brought it the new commits.
pub async fn pull_request(
    State(state): State<AppState>,
    Path(path): Path<PlacePath>,
    ApiJson(body): ApiJson<PullRequestBody>,
) -> ApiResult<Json<PullRequestView>> {
    if body.title.trim().is_empty() {
        return Err(ApiError::invalid("empty_title", "the title is empty"));
    }
    let task = task_id(path.task.clone());
    let of = task.clone();
    let pushed = blocking(&state, move |core| {
        let place = find_place(core, &of, &path.place)?;
        let pushed = push(core, &path, &place, &body);
        changed(core, &of);
        pushed
    });
    let pushed = pushed.await;
    crate::file_count::recount(&state.core, &task);
    let (place, request) = pushed?;
    let host = Arc::clone(&state.core.git_host);
    let made = host.create_pr(&request).await;
    let made = made.map_err(|why| ApiError::conflict("pull_request_failed", why))?;
    let Some(made) = made else {
        let why = "the main branch already has all of this work";
        return Err(ApiError::conflict("nothing_to_propose", why));
    };
    let url = made.url.clone();
    crate::pulls::refresh_soon(&state.core, &task);
    blocking(&state, move |core| {
        let how = Delivery::PullRequest { url: made.url };
        let branch = request.branch.unwrap_or_default();
        crate::delivered::write(core, &task, by_human(&place, branch, how));
        changed(core, &task);
        Ok(())
    })
    .await?;
    Ok(Json(PullRequestView { url }))
}

fn push(
    core: &Core,
    path: &PlacePath,
    place: &Place,
    body: &PullRequestBody,
) -> ApiResult<(Place, PrRequest)> {
    let repo = open_repo(place)?;
    let refused = |e| action_error(&place.shown_dir(), e);
    // Before anything is committed or sent.
    let lack = core
        .git_host
        .lacks(RemoteAction::PullRequest, &place.dir, false);
    if let Some(lack) = lack {
        return Err(ApiError::conflict("pull_request_unavailable", lack.text()));
    }
    let state = repo.work_state().map_err(git_error)?;
    let Some(branch) = state.branch.clone() else {
        return Err(refused(honeypot_git::ActionError::DetachedHead));
    };
    if state.main.as_ref() == Some(&branch) {
        return Err(refused(honeypot_git::ActionError::OnMain));
    }
    let record = record_of(core, &task_id(path.task.clone()))?;
    let Some(execution) = record.human_executions().next_back().cloned() else {
        return Err(ApiError::conflict("nothing_to_propose", "no work was done"));
    };
    body.before.prepare(core, path, place, &repo)?;
    if repo.has_uncommitted_changes().map_err(git_error)? {
        return Err(refused(honeypot_git::ActionError::UncommittedChanges));
    }
    repo.push_branch().map_err(refused)?;
    let request = PrRequest {
        execution,
        repo: place.name.clone(),
        workdir: place.dir.clone(),
        branch: Some(branch),
        title: body.title.trim().to_owned(),
        body: body.body.clone(),
    };
    Ok((place.clone(), request))
}
