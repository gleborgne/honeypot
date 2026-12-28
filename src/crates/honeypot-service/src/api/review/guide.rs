//! `GET /executions/{e}/review/guide`: what a review shows, request by request (spec §8
//! "Reviewing the result"). A second review asks only for what moved since the first one.

use std::cmp::Reverse;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use honeypot_core::projection::{ExecutionState, LastReview, PointState, TaskPoint, TaskRecord};
use honeypot_core::review_guide::{
    CriterionOpinion, PointVerdict, RequestState, RestFile, ReviewCriterion, ReviewGuide,
    ReviewRequest, ReviewRest, SinceAgreed, points_of, proof, request_state, same_file,
};
use honeypot_core::{
    EditedFile, ExecutionId, ExecutionStatus, RepoEdits, RequestId, TaskId, file_class::file_class,
};
use honeypot_engine::marks::{self, Base, Place};
use honeypot_engine::tools::VerdictRecord;
use honeypot_workspace::WorkspaceError;
use honeypot_workspace::point_marks::{code_between, trees_of};
use serde::Deserialize;

use super::{Compared, blocking};
use crate::AppState;
use crate::api::executions::lookup;
use crate::api::points::{Judged, state_of};
use crate::api::tasks::unknown_task;
use crate::api::{ApiQuery, execution_id, verdict};
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

mod code;

use code::{Agreed, Codes, PointCode};

#[derive(Deserialize)]
pub struct GuideQuery {
    /// The review the screen shows: refused once another one waits.
    #[serde(default)]
    request: Option<String>,
}

pub async fn get(
    State(state): State<AppState>,
    Path(execution): Path<String>,
    ApiQuery(query): ApiQuery<GuideQuery>,
) -> ApiResult<Json<ReviewGuide>> {
    let core = Arc::clone(&state.core);
    let id = execution_id(execution);
    let asked = query.request.map(RequestId::from);
    blocking(move || guide(&core, &id, asked.as_ref()))
        .await
        .map(Json)
}

fn guide(core: &Core, id: &ExecutionId, asked: Option<&RequestId>) -> ApiResult<ReviewGuide> {
    // First: it waits for the snapshots already asked, which the journal must hold.
    let gate = match core.engine.state(id) {
        Some(_) => core.engine.gate_edits(id)?,
        None => None,
    };
    let (exec, state) = lookup(core, id)?;
    let waits = state
        .pending
        .iter()
        .find(|(_, p)| p.kind.waiting_status() == ExecutionStatus::WaitingReview)
        .map(|(request, _)| request.clone());
    if let Some(asked) = asked.filter(|asked| waits.as_ref() != Some(*asked)) {
        return Err(ApiError::not_found(
            "unknown_request",
            format!("no pending review {asked}"),
        ));
    }
    let board = core.board();
    let record = board
        .tasks
        .get(&exec.task)
        .ok_or_else(|| unknown_task(&exec.task))?;
    let run = Compared::new(id, &exec, &state);
    let trees = Trees::now(
        &state,
        &run.places,
        gate.as_ref().map(|g| &*g.edits.revision),
    );
    let codes = Codes::new(core, record, id, run, &state);
    let said = verdict::of_run(&state, &exec.folder.run_artifacts(id));
    let last = state.gates.last_review.as_ref();
    let criteria = criteria(record, said.as_ref());

    let mut linked = Linked::default();
    let mut requests = Vec::new();
    let points: Vec<&TaskPoint> = points_of(record, id).into_iter().collect();
    for (point, code) in points.iter().zip(codes.of_points(&points)) {
        let state = state_of(core, point);
        let request = request(code, &trees, last, point, state, &mut linked);
        requests.push(ReviewRequest {
            criteria: criteria
                .iter()
                .filter(|c| c.points.contains(&point.id))
                .map(|c| c.id)
                .collect(),
            verdict: said.as_ref().and_then(|said| opinion_on(said, point)),
            ..request
        });
    }
    let refused_before = |request: &ReviewRequest| {
        let point = record.point(request.point);
        let rounds = point.map_or(&[][..], |p| &p.rounds);
        let earlier = rounds.iter().rev().skip(1);
        let refused = |round: &honeypot_core::projection::PointRound| {
            round.opinion.as_ref().is_some_and(|o| !o.good)
        };
        earlier.clone().any(refused)
            || (request.state == RequestState::ToResume && rounds.last().is_some_and(refused))
    };
    requests.sort_by_key(|request| match request.state {
        RequestState::Unchanged => (true, Reverse(false)),
        _ => (false, Reverse(refused_before(request))),
    });
    let by_hand_now = gate.map(|gate| gate.edits.repos).unwrap_or_default();
    let (rest, rest_gone) = rest(&codes.run, &trees, &state, last, &by_hand_now, &linked)?;
    let guide = ReviewGuide {
        open_points: match &waits {
            Some(_) => super::decision::left_behind(core, record, id, &state),
            None => Vec::new(),
        },
        request: waits,
        again: last.is_some(),
        batch: batch(core, &exec.task, id, last)?,
        requests,
        rest,
        rest_gone,
        criteria,
    };
    core.issued.note_guide(&exec.task, &guide, &trees.now);
    Ok(guide)
}

/// The points of a run the guide asks the human to look at, and what they were when the code was
/// read.
#[derive(PartialEq, Default)]
pub(super) struct ToCheck {
    pub ids: Vec<u64>,
    of: Vec<(u64, Judged)>,
}

/// The points an approval of `id` may find good: answered, or good already.
fn answered<'a>(core: &Core, record: &'a TaskRecord, id: &ExecutionId) -> Vec<&'a TaskPoint> {
    let mut points = points_of(record, id);
    points.retain(|p| matches!(state_of(core, p), PointState::ToCheck | PointState::Good));
    points
}

fn versions(points: &[&TaskPoint]) -> Vec<(u64, Judged)> {
    points.iter().map(|p| (p.id, Judged::of(p))).collect()
}

impl ToCheck {
    /// Nothing was said of these points since.
    pub fn holds(&self, core: &Core, record: &TaskRecord, id: &ExecutionId) -> bool {
        versions(&answered(core, record, id)) == self.of
    }
}

/// Reads Git when a point is good already: its files may have changed since. Not with the gate
/// of the task: the caller takes it after, and looks whether this still [holds](ToCheck::holds).
pub(super) fn to_check(core: &Core, id: &ExecutionId) -> ApiResult<ToCheck> {
    let (exec, _) = lookup(core, id)?;
    let board = core.board();
    let record = { board.tasks.get(&exec.task) }.ok_or_else(|| unknown_task(&exec.task))?;
    let points = answered(core, record, id);
    let good = |p: &&TaskPoint| state_of(core, p) == PointState::Good;
    let agreed: Vec<&TaskPoint> = points.iter().copied().filter(good).collect();
    let mut same = Vec::new();
    if !agreed.is_empty() {
        // First, as in the guide: it waits for the snapshots already asked.
        let gate = match core.engine.state(id) {
            Some(_) => core.engine.gate_edits(id)?,
            None => None,
        };
        let (exec, state) = lookup(core, id)?;
        let run = Compared::new(id, &exec, &state);
        let revision = gate.as_ref().map(|gate| &*gate.edits.revision);
        let trees = Trees::now(&state, &run.places, revision);
        let codes = Codes::new(core, record, id, run, &state);
        for (point, code) in agreed.iter().zip(codes.of_points(&agreed)) {
            let seen = point.opinion().and_then(|opinion| opinion.seen.as_deref());
            if trees.since(seen, &code).moved == SinceAgreed::Same {
                same.push(point.id);
            }
        }
    }
    let ids = points.iter().map(|p| p.id);
    Ok(ToCheck {
        ids: ids.filter(|id| !same.contains(id)).collect(),
        of: versions(&points),
    })
}

/// The files the requests explain: the repository of each one, and what its point did of it.
#[derive(Default)]
struct Linked(Vec<(String, EditedFile)>);

impl Linked {
    fn holds(&self, repo: &str, file: &EditedFile) -> bool {
        let mut known = self.0.iter();
        known.any(|(r, f)| r == repo && same_file(f, file))
    }
}

/// The content of each repository of the run now, in the order of the run. Empty: not known.
pub(super) struct Trees {
    places: Vec<Place>,
    now: Vec<String>,
}

impl Trees {
    fn now(state: &ExecutionState, places: &[Place], revision: Option<&str>) -> Self {
        let places = super::in_order(state, places).unwrap_or_default();
        let known = revision.map(|revision| trees_of(revision, places.len()));
        let now = known.filter(|trees| !trees.is_empty()).unwrap_or_else(|| {
            let trees = places.iter().map(|place| Ok(place.code()?.tree));
            trees
                .collect::<Result<_, WorkspaceError>>()
                .unwrap_or_default()
        });
        Self { places, now }
    }

    /// Asked again only when it is not known: it reads every file.
    fn of(&self, place: &Place) -> Option<String> {
        let known = { self.places.iter().zip(&self.now) }.find(|(p, _)| p.repo == place.repo);
        known
            .map(|(_, tree)| tree.clone())
            .or_else(|| Some(place.code().ok()?.tree))
    }
}

fn request(
    code: PointCode,
    trees: &Trees,
    last: Option<&LastReview>,
    point: &TaskPoint,
    state: PointState,
    linked: &mut Linked,
) -> ReviewRequest {
    let agreed = match (state, point.opinion()) {
        (PointState::Good, Some(opinion)) => trees.since(opinion.seen.as_deref(), &code),
        _ => Agreed::same(),
    };
    linked.0.extend(code.files);
    let round = point.rounds.last();
    let answer = round.and_then(|round| round.answer.clone());
    let refused = point.rounds.iter().rev().filter_map(|r| r.opinion.as_ref());
    let refused = { refused }.find(|opinion| !opinion.good);
    let answered = last.map(|last| last.at);
    ReviewRequest {
        point: point.id,
        number: point.number,
        title: point.item.title.clone(),
        round: u32::try_from(point.rounds.len()).unwrap_or(u32::MAX),
        state: request_state(point, state, answered, agreed.moved),
        proof: answer
            .as_ref()
            .and_then(|a| a.text.as_deref())
            .and_then(proof),
        answer,
        sent_back: refused.and_then(|opinion| opinion.note.clone()),
        criteria: Vec::new(),
        verdict: None,
        repos: code.last,
        mixed_with: code.mixed_with,
        since_agreed: (agreed.moved == SinceAgreed::Moved).then_some(agreed.code),
    }
}

/// What a reviewing agent says of the point. Never the opinion of the human.
fn opinion_on(said: &VerdictRecord, point: &TaskPoint) -> Option<PointVerdict> {
    let found = said.checked.iter().find(|v| point.is(v.id))?;
    Some(PointVerdict {
        id: point.id,
        ..found.clone()
    })
}

fn criteria(record: &TaskRecord, said: Option<&VerdictRecord>) -> Vec<ReviewCriterion> {
    let said = said.map(|said| (said, &said.criteria));
    let known = |ids: &[u64]| {
        let ids = record.point_ids(ids);
        ids.into_iter()
            .filter(|id| record.point(*id).is_some())
            .collect()
    };
    let criteria = (1..).zip(&record.success_criteria);
    criteria
        .map(|(id, text): (u32, &String)| {
            let found = said.and_then(|(said, all)| {
                let of = |c: &&_| {
                    let c: &honeypot_engine::tools::CriterionVerdict = c;
                    match c.id {
                        Some(named) => named == id,
                        None => c.criterion.trim() == text.trim(),
                    }
                };
                all.iter().find(of).map(|c| (said, c))
            });
            ReviewCriterion {
                id,
                text: text.clone(),
                points: found.map(|(_, c)| known(&c.points)).unwrap_or_default(),
                verdict: found.map(|(said, c)| CriterionOpinion {
                    passed: c.met,
                    note: c.comment.clone(),
                    by: said.agent.clone(),
                }),
            }
        })
        .collect()
}

/// The last batch of the run of the human, unless they reviewed it already.
fn batch(
    core: &Core,
    task: &TaskId,
    run: &ExecutionId,
    last: Option<&LastReview>,
) -> ApiResult<Option<honeypot_core::projection::BatchEntry>> {
    let task = core.task(task)?;
    Ok(task.read(|state| {
        let main = state.main_run(run);
        let entry = state.logbook.iter().rev().find(|entry| {
            state.main_run(&entry.batch.execution()) == main
                && last.is_none_or(|last| entry.ended_at > last.at)
        });
        entry.cloned()
    }))
}

/// The changes since the last review, or all of them, that no request explains; whether some of
/// them cannot be read any more.
fn rest(
    run: &Compared,
    trees: &Trees,
    state: &ExecutionState,
    last: Option<&LastReview>,
    by_hand_now: &[RepoEdits],
    linked: &Linked,
) -> ApiResult<(ReviewRest, bool)> {
    let mut rest = ReviewRest::default();
    let mut lost = false;
    for place in &run.places {
        let (base, since) = match reviewed(place, last)? {
            Some((base, seq)) => (Some(base), seq),
            None => (run.start(place)?.or_else(|| Some("HEAD".to_owned())), 0),
        };
        let now = trees.of(place);
        let code = code_between(&place.workdir, &place.repo, base.as_deref(), now.as_deref())
            .map_err(ApiError::internal)?;
        lost |= code.gone;
        let written = state
            .gates
            .hand_edits
            .iter()
            .filter(|record| record.seq > since && !record.put_aside.contains_key(&place.repo))
            .flat_map(|record| &record.edits.repos);
        let hand: Vec<&EditedFile> = written
            .chain(by_hand_now)
            .filter(|repo| repo.repo == place.repo)
            .flat_map(|repo| &repo.files)
            .collect();
        for file in code.files {
            let by_hand = hand.iter().any(|h| same_file(h, &file));
            if by_hand || !linked.holds(&place.repo, &file) {
                let class = file_class(&file.path);
                let file = RestFile {
                    repo: place.repo.clone(),
                    file,
                    by_hand,
                };
                rest.add(class, file);
            }
        }
        rest.more_files = rest.more_files.saturating_add(code.more_files);
    }
    Ok((rest, lost))
}

/// The code of the last review in a repository, and its line in the journal. `None` without a
/// review, or when its code can no longer be compared: all the changes are shown then.
fn reviewed(place: &Place, last: Option<&LastReview>) -> ApiResult<Option<(String, u64)>> {
    let Some(last) = last else {
        return Ok(None);
    };
    let mark = last.repos.iter().find(|mark| mark.repo == place.repo);
    let base = marks::review_base(place, mark).map_err(super::unread)?;
    Ok(match base {
        (Base::LastReview, Some(base)) => Some((base, last.seq)),
        _ => None,
    })
}
