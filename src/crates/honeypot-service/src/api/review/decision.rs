//! The answer of the human to a review, and what it makes of the points of the task: the points
//! still open get one choice for all of them, the ones the human did not look at are accepted
//! with the work.

use honeypot_core::answered::DeviceRef;
use honeypot_core::projection::{ExecutionState, PointState, TaskPoint, TaskRecord};
use honeypot_core::review_guide::{open_points, points_of};
use honeypot_core::{
    ExecutionId, HumanAnswer, OpenChoice, OpenPoints, PointChange, PointChanged, PointsTo,
    RequestId, TaskEvent, TaskId,
};
use honeypot_engine::EngineError;
use honeypot_engine::messages;
use honeypot_harness::UserMessage;
use serde::Serialize;

use super::words::Draft;
use super::{Words, delivery, guide, issued};
use crate::api::inbox::is_final_review;
use crate::api::points::{
    announce, closed, corrections, follow_up, settle, stale, state_of, stopped,
};
use crate::api::tasks::unknown_task;
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

/// How many times an approval reads the code again when the points move meanwhile.
const LOOKS: usize = 3;

/// What an answer did of the points of the task.
#[derive(Debug, Default, Serialize)]
pub struct Decided {
    /// Points the human had not looked at: the approval found them good.
    #[serde(skip_serializing_if = "is_zero")]
    accepted: u32,
    /// What became of the points still open.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::api) open: Option<OpenChoice>,
    /// The task that took them.
    #[serde(skip_serializing_if = "Option::is_none")]
    follow_up: Option<TaskId>,
    #[serde(skip)]
    pub(in crate::api) message: Option<(UserMessage, Draft)>,
    #[serde(skip)]
    pub(in crate::api) message_failed: bool,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // The signature serde asks for.
fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl Decided {
    pub fn is_empty(&self) -> bool {
        self.accepted == 0 && self.open.is_none()
    }
}

/// A review that waits.
#[derive(Clone, Copy)]
pub(in crate::api) struct Review<'a> {
    pub task: &'a TaskId,
    pub run: &'a ExecutionId,
    pub request: &'a RequestId,
}

impl Review<'_> {
    fn is_gone(self) -> ApiError {
        let text = format!("no pending request {}", self.request);
        ApiError::not_found("unknown_request", text)
    }
}

/// Answers a review. Not from the async threads: it waits for the gate of the task, and Git
/// looks at the code.
pub(in crate::api) fn answer(
    core: &Core,
    run: &ExecutionId,
    request: &RequestId,
    answer: HumanAnswer,
    mut words: Words,
    device: Option<DeviceRef>,
) -> ApiResult<Decided> {
    let task = core
        .exec_ref(run)
        .map(|run| run.task)
        .ok_or_else(|| ApiError::not_found("unknown_execution", format!("no execution {run}")))?;
    let review = Review {
        task: &task,
        run,
        request,
    };
    if let HumanAnswer::Approve { comment } = answer {
        return with_accepted(core, &task, run, |accepted| {
            approve(core, review, accepted, comment, words, device)
        });
    }
    let runtime = core.task(&task)?;
    let _gate = runtime.gate.blocking_lock();
    settle(core, &task)?;
    let draft = words.draft(core, &task)?;
    let answer = match answer {
        HumanAnswer::Reject { feedback } if words.has_images() => {
            let message = words.take_message(Some(&feedback), core);
            messages::validate(&message, true)?;
            let feedback = delivery::feedback(core, run, message)?;
            HumanAnswer::Reject { feedback }
        }
        answer => answer,
    };
    let words = words.into_review(judged(core, review)?, None);
    core.engine
        .answer_gate_from(run, request, answer, words, device)?;
    draft.sent(core, &task);
    Ok(Decided::default())
}

/// Reads which points an approval of `run` finds good, then does `approve` with the gate of the
/// task, once what was on its way is settled. Git may take its time: nobody waits for it but the
/// approval. Points that move meanwhile are read again.
pub(in crate::api) fn with_accepted<T>(
    core: &Core,
    task: &TaskId,
    run: &ExecutionId,
    approve: impl FnOnce(Vec<u64>) -> ApiResult<T>,
) -> ApiResult<T> {
    let runtime = core.task(task)?;
    for _ in 0..LOOKS {
        let looked = guide::to_check(core, run)?;
        let _gate = runtime.gate.blocking_lock();
        settle(core, task)?;
        let board = core.board();
        let record = board.tasks.get(task).ok_or_else(|| unknown_task(task))?;
        if looked.holds(core, record, run) {
            return approve(looked.ids);
        }
    }
    Err(stale())
}

/// What a plain approval of the review that waits in `run` would be refused for: points still
/// open, or files changed by hand that nobody saw. A phone answers for the code it showed
/// (`seen`) and no other. Reads Git.
pub(in crate::api) fn check_plain(
    core: &Core,
    task: &TaskId,
    run: &ExecutionId,
    seen: Option<&str>,
    from_device: bool,
) -> ApiResult<()> {
    let board = core.board();
    let record = board.tasks.get(task).ok_or_else(|| unknown_task(task))?;
    if let Some(state) = core.engine.state(run) {
        let left = left_behind(core, record, run, &state);
        if !left.is_empty() {
            return Err(still_open(left));
        }
    }
    let gate = core.engine.gate_edits(run)?;
    if (gate.as_ref()).is_some_and(|gate| !gate.edits.repos.is_empty()) {
        return Err(EngineError::HandEdits.into());
    }
    let now = gate.as_ref().map(|gate| gate.edits.revision.as_str());
    if from_device && (now.is_none() || now != seen) {
        return Err(EngineError::CodeChanged.into());
    }
    Ok(())
}

pub(in crate::api) fn still_open(left: Vec<u64>) -> ApiError {
    let text = "some points are still open: say what becomes of them";
    ApiError::conflict("open_points", text).with("open_points", left)
}

/// The caller holds the gate of the task, and settled what was on its way. `accepted`: the
/// points the human did not look at, or whose files changed since they agreed.
pub(in crate::api) fn approve(
    core: &Core,
    review: Review<'_>,
    accepted: Vec<u64>,
    comment: Option<String>,
    mut words: Words,
    device: Option<DeviceRef>,
) -> ApiResult<Decided> {
    let Review { task, run, request } = review;
    let board = core.board();
    let record = board.tasks.get(task).ok_or_else(|| unknown_task(task))?;
    let state = core.engine.state(run).ok_or_else(|| review.is_gone())?;
    let left = left_behind(core, record, run, &state);
    let choice = match words.open {
        // Chosen while a point was open, and none is any more: they did not mean a plain
        // approval, so nothing is decided for them.
        Some(OpenChoice::SendBack | OpenChoice::NewTask | OpenChoice::MarkDone)
            if left.is_empty() =>
        {
            let text = "no point is open any more: look at the review again";
            return Err(ApiError::conflict("nothing_open", text));
        }
        _ if left.is_empty() => None,
        Some(choice) => Some(choice),
        None => return Err(still_open(left)),
    };
    if choice == Some(OpenChoice::SendBack) {
        let message = words.take_corrections(comment);
        if !message.images.is_empty() {
            messages::validate(&message, true)?;
        }
        words.set_message(delivery::feedback(core, run, message)?);
        corrections::send_back(core, review, left, words, device)?;
        return Ok(Decided {
            open: choice,
            ..Decided::default()
        });
    }
    let mut draft = Some(words.draft(core, task)?);
    let message = words.take_message(comment.as_deref(), core);
    let last = state
        .pending
        .get(request)
        .is_some_and(|p| is_final_review(&state, p));
    let mut decided = Decided::default();
    let mut comment = comment;
    if !message.text.trim().is_empty() || !message.images.is_empty() {
        if last {
            // The answer is recorded first. The caller either continues the agent or closes.
            decided.message = draft.take().map(|draft| (message, draft));
        } else {
            match messages::validate(&message, true)
                .map_err(ApiError::from)
                .and_then(|()| delivery::feedback(core, run, message))
            {
                Ok(text) => comment = Some(text),
                Err(error) => {
                    tracing::warn!(execution = %run, error = %error.message, "approval feedback was not prepared");
                    decided.message_failed = true;
                }
            }
        }
    }
    let mark_done = choice == Some(OpenChoice::MarkDone);
    let recorded_choice = choice.filter(|choice| *choice != OpenChoice::MarkDone);
    let open = recorded_choice.map(|choice| OpenPoints {
        choice,
        points: left.clone(),
    });
    let mut judged = judged(core, review)?;
    if mark_done {
        for id in &left {
            if !judged.contains(id) {
                judged.push(*id);
            }
        }
    }
    let words = words.into_review(judged, open);
    let answer = HumanAnswer::Approve { comment };
    if left.is_empty() && accepted.is_empty() {
        core.engine
            .answer_gate_from(run, request, answer, words, device)?;
        if !decided.message_failed
            && let Some(draft) = draft
        {
            draft.sent(core, task);
        }
        return Ok(decided);
    }
    let to = PointsTo::Approval {
        execution: run.clone(),
        request: request.clone(),
        choice: recorded_choice,
        accepted: accepted.clone(),
    };
    let intent = announce(core, task, left.clone(), to)?;
    let answered = core
        .engine
        .answer_gate_from(run, request, answer, words, device);
    if let Err(e) = answered {
        closed(core, task, &intent, None);
        return Err(e.into());
    }
    if !decided.message_failed
        && let Some(draft) = draft
    {
        draft.sent(core, task);
    }
    let follow_up = match apply(core, task, run, recorded_choice, &left, &accepted) {
        Ok(follow_up) => {
            closed(core, task, &intent, None);
            follow_up
        }
        // The work is approved. The intention stays open: the next command does the rest.
        Err(e) => {
            tracing::error!(task = %task, error = %e.message, "the points an approval left");
            None
        }
    };
    Ok(Decided {
        accepted: u32::try_from(accepted.len()).unwrap_or(u32::MAX),
        open: choice,
        follow_up,
        ..decided
    })
}

/// What an approval that is in makes of the points: `ids` were still open, `accepted` were
/// answered. Done again after a stop, it does only what is left. The caller holds the gate.
pub(in crate::api) fn apply(
    core: &Core,
    task: &TaskId,
    run: &ExecutionId,
    choice: Option<OpenChoice>,
    ids: &[u64],
    accepted: &[u64],
) -> ApiResult<Option<TaskId>> {
    let board = core.board();
    let record = board.tasks.get(task).ok_or_else(|| unknown_task(task))?;
    let review = core.exec_state(run).and_then(|st| st.gates.last_review);
    let answered = review.as_ref().map(|review| review.at);
    let seen = review.and_then(|review| issued::seen_at(core, task, run, &review));
    // Good before this approval: found good again, for the code of now.
    let renewed = |point: &TaskPoint| {
        let opinion = point
            .opinion()
            .filter(|_| state_of(core, point) == PointState::Good);
        opinion.is_some_and(|opinion| answered.is_some_and(|at| opinion.at <= at))
    };
    let change = |point: &TaskPoint, change| {
        let id = point.id;
        core.append_task(task, TaskEvent::PointChanged(PointChanged { id, change }))
    };
    for point in accepted.iter().filter_map(|id| record.point(*id)) {
        if state_of(core, point) == PointState::ToCheck || renewed(point) {
            let good = PointChange::Judged {
                good: true,
                note: point.opinion().and_then(|opinion| opinion.note.clone()),
                seen: seen.clone(),
            };
            change(point, good)?;
        }
    }
    match choice {
        Some(OpenChoice::SendBack) => Ok(None),
        // An approval with no open-point disposal records its explicitly judged IDs here.
        // Before this choice existed an intent with no choice always had an empty ID list.
        None | Some(OpenChoice::MarkDone) => {
            for id in ids {
                let board = core.board();
                let record = board.tasks.get(task).ok_or_else(|| unknown_task(task))?;
                if let Some(point) = record.point(*id).filter(|p| !state_of(core, p).is_closed()) {
                    if point.carried_by().is_some() {
                        crate::api::points::remove_from_message(core, task, record, point)?;
                    }
                    change(
                        point,
                        PointChange::Judged {
                            good: true,
                            note: None,
                            seen: seen.clone(),
                        },
                    )?;
                }
            }
            Ok(None)
        }
        Some(OpenChoice::NewTask) => follow_up(core, task, ids.to_vec(), None).map(Some),
        Some(OpenChoice::Accept) => {
            let locale = core.concierge.language();
            let reason = honeypot_i18n::translate_in(&locale, "review.point_left_out", &[]);
            for id in ids {
                // The messages that carry them change one after the other.
                let board = core.board();
                let record = board.tasks.get(task).ok_or_else(|| unknown_task(task))?;
                let point = record.point(*id);
                if let Some(point) = point.filter(|p| !state_of(core, p).is_closed()) {
                    let point = stopped(core, task, record, point)?;
                    let reason = Some(reason.clone());
                    change(&point, PointChange::Dropped { reason })?;
                }
            }
            Ok(None)
        }
    }
}

/// The points an approval of the review that waits in `run` would leave behind. None when the
/// approval ends nothing: a review in the middle of a run, or of a run another one started.
pub(in crate::api) fn left_behind(
    core: &Core,
    record: &TaskRecord,
    run: &ExecutionId,
    state: &ExecutionState,
) -> Vec<u64> {
    let ends = state.pending.values().any(|p| is_final_review(state, p));
    if !ends || record.execution(run).is_none_or(|e| e.origin.is_some()) {
        return Vec::new();
    }
    let below = record.runs_below(run);
    let ours = |id: &ExecutionId| id == run || below.iter().any(|e| e.execution == *id);
    let live = |id: &ExecutionId| core.exec_state(id).is_some_and(|state| state.may_answer());
    let mut left = open_points(record, live);
    left.retain(|id| {
        let Some(point) = record.point(*id) else {
            return false;
        };
        // Another run has it, and goes on.
        let busy = matches!(state_of(core, point), PointState::Sent | PointState::Doing);
        let round = point.rounds.last();
        let worker = round.and_then(|r| Some(&r.worker.as_ref()?.execution));
        let mut runs = round.and_then(|r| r.execution.as_ref()).into_iter();
        !busy || runs.by_ref().chain(worker).any(ours)
    });
    left
}

/// The points the human judged since the last review of the run.
pub(in crate::api) fn judged(core: &Core, review: Review<'_>) -> ApiResult<Vec<u64>> {
    let state = core.engine.state(review.run);
    let state = state.ok_or_else(|| review.is_gone())?;
    let before = state.gates.last_review.map(|last| last.at);
    let board = core.board();
    let record = board.tasks.get(review.task);
    let points = record.map(|record| points_of(record, review.run));
    let now = |point: &&TaskPoint| {
        let opinion = point.opinion();
        opinion.is_some_and(|o| before.is_none_or(|before| o.at > before))
    };
    let points = points.into_iter().flatten().filter(now);
    Ok(points.map(|p| p.id).collect())
}
