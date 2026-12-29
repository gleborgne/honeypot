//! `GET /projects/{p}/overview`: what a project is, at a glance (the sheet of a project).

use std::collections::HashMap;

use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use honeypot_core::project_overview::{NextWork, ProjectOverview, RepoGlance, WeekShare, share};
use honeypot_core::{HarnessKind, ProjectId};
use honeypot_git::Repo;
use honeypot_workspace::remote::host_of;
use jiff::SignedDuration;

use super::project_id;
use crate::core::Core;
use crate::error::ApiResult;
use crate::{AppState, repeats};

const WEEK: SignedDuration = SignedDuration::from_hours(7 * 24);

pub fn routes() -> Router<AppState> {
    Router::new().route("/projects/{project}/overview", get(read))
}

async fn read(
    State(state): State<AppState>,
    Path(project): Path<String>,
) -> ApiResult<Json<ProjectOverview>> {
    super::thread::journal_read(move || {
        let (core, project) = (&state.core, project_id(project));
        core.project(&project)?;
        let catalog = core.catalog();
        let entry = catalog.projects.get(project.as_str());
        let config = entry.map(|e| &e.config.value);
        Ok(Json(ProjectOverview {
            description: config.and_then(|c| c.description.clone()),
            repos: entry
                .into_iter()
                .flat_map(|e| e.config.value.repos.iter().map(|r| (r, &e.home_dir)))
                .map(|(repo, home)| glance(repo.name.clone(), home.join(&repo.path)))
                .collect(),
            week: week(core, &project),
            next: next(core, &project)?,
        }))
    })
    .await
}

/// Read in the repository itself: the site is not asked.
fn glance(name: String, dir: std::path::PathBuf) -> RepoGlance {
    let repo = Repo::open(&dir).ok();
    let branch = repo
        .as_ref()
        .and_then(|r| r.current_branch().ok().flatten());
    let url = repo.and_then(|r| r.remote_url(branch.as_deref()).ok().flatten());
    RepoGlance {
        name,
        path: dir.display().to_string(),
        host: url.and_then(|url| host_of(&url)),
        branch,
    }
}

/// The part of the project in the runs launched these seven days. Turns without a figure are in
/// neither side.
fn week(core: &Core, project: &ProjectId) -> Vec<WeekShare> {
    let since = core.now().checked_sub(WEEK).unwrap_or(jiff::Timestamp::MIN);
    let mut used: HashMap<HarnessKind, (u64, u64)> = HashMap::new();
    for record in core.board().tasks.values() {
        for run in record.executions.iter().filter(|r| r.created_at >= since) {
            let tokens = core.read_exec(&run.execution, |state| {
                let agents = state.agents.iter();
                agents
                    .filter_map(|(id, agent)| {
                        let known = state.tokens.of(id).known?;
                        let all = known.input_tokens.saturating_add(known.output_tokens);
                        Some((agent.harness?, all))
                    })
                    .collect::<Vec<_>>()
            });
            for (harness, tokens) in tokens.unwrap_or_default() {
                let (own, all) = used.entry(harness).or_default();
                *all = all.saturating_add(tokens);
                if run.project == *project {
                    *own = own.saturating_add(tokens);
                }
            }
        }
    }
    let shares = used.into_iter().map(|(harness, (own, all))| WeekShare {
        harness,
        percent: share(own, all),
    });
    let mut shares: Vec<_> = shares.filter(|s| s.percent > 0).collect();
    shares.sort_by_key(|s| (std::cmp::Reverse(s.percent), s.harness.to_string()));
    shares
}

/// The first of the planned launches and the recurring tasks.
fn next(core: &Core, project: &ProjectId) -> ApiResult<Option<NextWork>> {
    let board = core.board();
    let planned = board.scheduled.iter().filter_map(|(task, plan)| {
        let record = board.tasks.get(task)?;
        record.projects.contains(project).then(|| NextWork {
            title: record.title.clone(),
            at: plan.at,
            task: Some(task.clone()),
        })
    });
    let coming_back = repeats::list(core, project)?.repeats.into_iter();
    let coming_back = coming_back.filter(|r| !r.repeat.paused).map(|r| NextWork {
        title: r.repeat.draft.title,
        at: r.repeat.next,
        task: None,
    });
    Ok(planned.chain(coming_back).min_by_key(|n| n.at))
}
