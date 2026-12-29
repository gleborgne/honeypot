//! What the human decides of the remarks. A remark has no words for an agent: it becomes a point
//! of the human, and points leave the way they always do.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use honeypot_config::ResolvedOrchestration;
use honeypot_core::agent_review::{AgentReview, Remark, RemarkOutcome, RemarkRef};
use honeypot_core::event::{AgentReviewChange, DecidedRemark};
use honeypot_core::projection::{PointState, TaskPoint};
use honeypot_core::{ExecutionId, ProjectId, TaskId, WorkMode};
use honeypot_engine::WorkspaceMode;
use honeypot_git::Repo;
use serde::{Deserialize, Serialize};

use super::{check_shown, current, journal};
use crate::AppState;
use crate::api::ApiJson;
use crate::api::executions::{StartBody, launch};
use crate::api::points::{add_one, can_leave, corrections, give_to_lead, locked, state_of};
use crate::api::tasks::{TaskPath, unknown_task};
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

/// Longest reason kept.
const REASON_CHARS: usize = 1_000;

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum Decision {
    /// Sent to the agent that did the work.
    Fix,
    /// Points of the task, that wait for the human.
    KeepAsPoints,
    Dismiss {
        #[serde(default)]
        reason: Option<String>,
    },
}

#[derive(Debug, Deserialize)]
pub struct DecideBody {
    ids: Vec<u32>,
    /// The review they were read in: each one numbers its remarks from 1. Absent: the last one.
    #[serde(default)]
    review: Option<ExecutionId>,
    #[serde(flatten)]
    decision: Decision,
}

/// How the points left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Sent {
    /// With the refusal of the review that waited.
    Review,
    /// To the agent still there.
    Agent,
    /// With a new run, from the work reviewed.
    Launch,
}

#[derive(Debug, Serialize)]
pub struct Decided {
    review: AgentReview,
    /// The points the remarks became, in the order of `ids`.
    points: Vec<u64>,
    /// `null`: nothing left.
    sent: Option<Sent>,
    /// The run that corrects.
    execution: Option<ExecutionId>,
}

/// What the lock of the task left to do.
enum Next {
    Over(Option<Sent>, Option<ExecutionId>),
    /// With these points.
    Launch(Box<Again>, Vec<u64>),
}

/// A launch like the one of the work reviewed.
struct Again {
    /// The run whose work was reviewed.
    run: ExecutionId,
    project: ProjectId,
    orchestration: String,
    resolved: ResolvedOrchestration,
    mode: WorkspaceMode,
    /// The work: name of the repository, where it is.
    repos: Vec<(String, PathBuf)>,
}

/// `POST …/agent-review/remarks`.
pub async fn decide(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
    ApiJson(body): ApiJson<DecideBody>,
) -> ApiResult<Json<Decided>> {
    // To its end: points without the run that was to correct them would only wait.
    let decided = tokio::spawn(async move {
        let task = path.task.clone();
        let applied = locked(&state, path, move |core, task, _| {
            let review = current(core, task)?;
            check_shown(&review, body.review.as_ref())?;
            apply(core, task, &review, &body.ids, body.decision)
        });
        let (points, next) = applied.await?;
        let core = &state.core;
        let (sent, execution) = match next {
            Next::Over(sent, execution) => (sent, execution),
            Next::Launch(again, points) => {
                let run = again.launch(core, &task, points).await?;
                (Some(Sent::Launch), Some(run))
            }
        };
        ApiResult::Ok(Decided {
            review: current(core, &task)?,
            points,
            sent,
            execution,
        })
    });
    decided.await.map_err(ApiError::internal)?.map(Json)
}

/// The remarks that nobody decided of yet.
fn open<'a>(review: &'a AgentReview, ids: &[u32]) -> ApiResult<Vec<&'a Remark>> {
    let once: BTreeSet<u32> = ids.iter().copied().collect();
    if ids.is_empty() || once.len() < ids.len() {
        return Err(ApiError::invalid(
            "invalid_remarks",
            "invalid remark selection",
        ));
    }
    let remarks = ids.iter().map(|id| review.remark(*id));
    let remarks: Option<Vec<&Remark>> = remarks.collect();
    let remarks = remarks
        .ok_or_else(|| ApiError::invalid("invalid_remarks", "no such remark in this review"))?;
    if ids.iter().any(|id| review.outcome_of(*id).is_some()) {
        return Err(ApiError::conflict(
            "remarks_handled",
            "a decision was already made on one of these remarks",
        ));
    }
    Ok(remarks)
}

/// The caller holds the gate of the task.
fn apply(
    core: &Core,
    task: &TaskId,
    review: &AgentReview,
    ids: &[u32],
    decision: Decision,
) -> ApiResult<(Vec<u64>, Next)> {
    let remarks = open(review, ids)?;
    let fix = matches!(decision, Decision::Fix);
    let mut points = Vec::new();
    let handled = |remarks| {
        journal(
            core,
            task,
            &review.execution,
            AgentReviewChange::Handled { remarks },
        )
    };
    if let Decision::Dismiss { reason } = decision {
        let reason = reason.map(|r| r.trim().chars().take(REASON_CHARS).collect::<String>());
        let reason = reason.filter(|r| !r.is_empty());
        let outcome = RemarkOutcome::Dismissed { reason };
        let all = ids.iter().map(|id| DecidedRemark {
            id: *id,
            outcome: outcome.clone(),
        });
        handled(all.collect())?;
        return Ok((points, Next::Over(None, None)));
    }
    // Refused before anything is written.
    let route = if fix {
        Some(Route::of(core, task, review)?)
    } else {
        None
    };
    for remark in remarks {
        let made_from = RemarkRef {
            review: review.execution.clone(),
            id: remark.id,
        };
        let point = match already_made(core, task, &made_from) {
            Some(point) => point,
            None => {
                let (text, place) = remark.as_point();
                add_one(core, task, text, false, place, Some(made_from))?
            }
        };
        points.push(point);
        // One by one: a stop in between leaves one point at most without its remark, and the
        // next decision finds it.
        handled(vec![DecidedRemark {
            id: remark.id,
            outcome: RemarkOutcome::Point { point },
        }])?;
    }
    let next = match route {
        None => Next::Over(None, None),
        Some(route) => {
            // One made before a stop may have left since.
            let board = core.board();
            let record = board.tasks.get(task).ok_or_else(|| unknown_task(task))?;
            let waits = |id: &u64| record.point(*id).is_some_and(|p| can_leave(core, p));
            let leaving: Vec<u64> = points.iter().copied().filter(waits).collect();
            match leaving.is_empty() {
                true => Next::Over(None, None),
                false => route.send(core, task, review, &leaving)?,
            }
        }
    };
    Ok((points, next))
}

/// The point of this remark, when the service stopped before it could say so. One the human gave
/// up since is not brought back.
fn already_made(core: &Core, task: &TaskId, remark: &RemarkRef) -> Option<u64> {
    let board = core.board();
    let mut points = board.tasks.get(task)?.points.iter();
    let is = |point: &&TaskPoint| {
        point.remark.as_ref() == Some(remark) && state_of(core, point) != PointState::Dropped
    };
    points.find(is).map(|point| point.id)
}

/// How the points can go to whoever corrects.
enum Route {
    Gate(ExecutionId, honeypot_core::RequestId),
    Agent,
    Launch(Box<Again>),
}

impl Route {
    fn of(core: &Core, task: &TaskId, review: &AgentReview) -> ApiResult<Self> {
        let board = core.board();
        let record = board.tasks.get(task).ok_or_else(|| unknown_task(task))?;
        if let Some(request) = corrections::correcting_gate(core, &review.reviewed) {
            return Ok(Self::Gate(review.reviewed.clone(), request));
        }
        if crate::api::thread::recipient(core, record).is_some() {
            return Ok(Self::Agent);
        }
        Ok(Self::Launch(Box::new(Again::of(core, &review.reviewed)?)))
    }

    fn send(
        self,
        core: &Core,
        task: &TaskId,
        review: &AgentReview,
        points: &[u64],
    ) -> ApiResult<Next> {
        let board = core.board();
        let record = board.tasks.get(task).ok_or_else(|| unknown_task(task))?;
        match self {
            Self::Gate(run, request) => {
                corrections::refuse_with(core, task, record, (&run, &request), points)?;
                Ok(Next::Over(Some(Sent::Review), Some(run)))
            }
            Self::Agent => {
                if give_to_lead(core, task, record, points)? {
                    return Ok(Next::Over(Some(Sent::Agent), None));
                }
                // It left meanwhile.
                let again = Again::of(core, &review.reviewed)?;
                Ok(Next::Launch(Box::new(again), points.to_vec()))
            }
            Self::Launch(again) => Ok(Next::Launch(again, points.to_vec())),
        }
    }
}

impl Again {
    fn of(core: &Core, run: &ExecutionId) -> ApiResult<Self> {
        let gone = || ApiError::conflict("review_gone", "the run that was reviewed is gone");
        let exec = core.exec_ref(run).ok_or_else(gone)?;
        let state = core.exec_state(run).ok_or_else(gone)?;
        let workspace = state.workspace.ok_or_else(gone)?;
        Ok(Self {
            run: run.clone(),
            project: exec.project,
            orchestration: exec.orchestration,
            resolved: serde_json::from_value(state.resolved_config).map_err(ApiError::internal)?,
            mode: match workspace.mode {
                WorkMode::Worktree => WorkspaceMode::Worktree,
                WorkMode::CurrentBranch => WorkspaceMode::CurrentBranch,
            },
            repos: (workspace.repos.into_iter().map(|r| (r.name, r.workdir))).collect(),
        })
    }

    async fn launch(
        self,
        core: &Arc<Core>,
        task: &TaskId,
        points: Vec<u64>,
    ) -> ApiResult<ExecutionId> {
        let names = self.repos.iter().map(|(name, _)| name.clone()).collect();
        // No review asked: one in a row only.
        let mut body = StartBody::new(
            self.orchestration,
            Some(self.mode),
            Some(names),
            None,
            points,
            Vec::new(),
            false,
        );
        body.like(&self.resolved);
        if self.mode == WorkspaceMode::Worktree {
            let read = tokio::task::spawn_blocking(move || work_in(&self.repos, &self.run));
            body.work = read.await.map_err(ApiError::internal)??;
        }
        let started = launch(Arc::clone(core), self.project, task.clone(), body).await?;
        Ok(started.0)
    }
}

/// The commit that holds the work of each repository, what is not committed included. The folders
/// of `run` stay as they are; the snapshot goes when they do.
pub(in crate::api) fn work_in(
    repos: &[(String, PathBuf)],
    run: &ExecutionId,
) -> ApiResult<BTreeMap<String, String>> {
    let read = |path: &PathBuf| {
        let repo = Repo::open(path)?;
        if repo.has_uncommitted_changes()? {
            let snapshot = repo.create_checkpoint(run.as_str(), "agent-review")?;
            return Ok(Some(snapshot.commit));
        }
        repo.head()
    };
    let mut commits = BTreeMap::new();
    for (name, path) in repos {
        let commit = read(path).map_err(|e: honeypot_git::GitError| {
            ApiError::conflict("review_gone", format!("{name}: {e}"))
        })?;
        commits.extend(commit.map(|commit| (name.clone(), commit)));
    }
    Ok(commits)
}
