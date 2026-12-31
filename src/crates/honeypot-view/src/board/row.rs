//! One task as a row: its group, what it says, and since when.

use honeypot_core::{ExecutionStatus, KanbanColumn};
use jiff::Timestamp;

use super::groups::Turn;
use super::progress::progress;
use super::scene::{came_back, days_before, holds, over_at, somebody_works};
use super::{Group, Row, Scene, Tone, decision_text, landed};
use crate::agent_review;
use crate::agent_review::Standing;
use crate::decision_queue::ordered_requests;
use crate::request_summary::irreversible;
use crate::team::team_sentence;
use crate::viewmodel::{self, TaskState};
use honeypot_client::board::BoardTask;
use honeypot_client::{Decision, DecisionBody, TaskCard, api};
use honeypot_i18n::{tr, trf, trn};

pub(super) fn row(
    task: &BoardTask,
    scene: &Scene<'_>,
    turn: Turn,
    card: Option<&TaskCard>,
    asked: &[&Decision],
) -> Row {
    let Scene { tasks, now, .. } = *scene;
    let waiting_slot = card.and_then(|c| c.activity.waiting_slot.as_deref());
    // Its run is over, but the human wrote to an agent and it works again.
    let works_again =
        task.column == KanbanColumn::InProgress && task.status.is_some_and(api::is_final);
    let state = match works_again {
        true => TaskState::Running,
        false => TaskState::of_status(task.status, waiting_slot.is_some()),
    };
    let mut yours = ordered_requests(asked.iter().copied(), now);
    // While an agent reviews the work, nobody waits for the human to read it.
    if agent_review::is_reviewing(task) {
        yours.retain(|d| !matches!(d.body, DecisionBody::DiffReview { .. }));
    }
    let review = |d: &&Decision| matches!(d.body, DecisionBody::DiffReview { .. });
    let landed = landed::branch(task, yours.iter().copied().find(review));
    // Another request comes first, and the work is no longer to read.
    let asks_more = !yours.iter().all(review);
    if landed.is_some() && asks_more {
        yours.retain(|d| !review(d));
    }
    let landed = landed.filter(|_| !asks_more);
    let your_turn = yours
        .first()
        .filter(|first| turn == Turn::Asked || holds(task, first));
    let goes_on = !yours.is_empty() && your_turn.is_none();
    let stall = viewmodel::stalls_sentence(asked);
    let held = asked
        .iter()
        .any(|d| d.concierge_until.is_some_and(|until| until > now));
    let reason = card
        .and_then(|c| c.activity.reason.clone())
        .filter(|r| !r.trim().is_empty());
    let came_back = came_back(task);
    let finished = is_finished(task) && !came_back;
    let reviewed = agent_review::told(task, yours.first().copied());

    let (group, sentence, tone) = if task.closed_at.is_some() {
        (Group::Closed, tr("ui.board.say.closed"), Tone::Plain)
    } else if let Some(branch) = &landed {
        let said = trf("ui.board.say.landed", &[("branch", branch.clone())]);
        (Group::YourTurn, said, Tone::Plain)
    } else if let Some(first) = your_turn {
        let tone = match &first.body {
            DecisionBody::StepFailure { .. } => Tone::Alert,
            DecisionBody::Permission { tool, input, .. } if irreversible(tool, input) => {
                Tone::Alert
            }
            _ => Tone::Plain,
        };
        let said = team_sentence(task, first).or(reviewed.map(|(_, phrase)| phrase));
        let said = said.unwrap_or_else(|| {
            if viewmodel::quick_review_of(&first.body) == Some(viewmodel::QuickReview::Unchanged) {
                super::synthesis::review(task, first)
            } else {
                decision_text(first)
            }
        });
        (Group::YourTurn, said, tone)
    } else if let Some((standing, phrase)) = reviewed.filter(|_| !finished) {
        let group = match standing {
            Standing::Running => Group::Moving,
            _ => Group::YourTurn,
        };
        (group, phrase, Tone::Plain)
    } else if came_back {
        (Group::YourTurn, tr("ui.board.say.came_back"), Tone::Plain)
    } else if finished {
        let key = match state {
            TaskState::Cancelled => "ui.board.say.cancelled",
            _ => "ui.board.say.done",
        };
        (Group::Finished, tr(key), Tone::Plain)
    } else {
        match state {
            TaskState::Todo => draft(task, tasks),
            TaskState::Review if !goes_on => {
                (Group::YourTurn, tr("ui.board.say.review"), Tone::Plain)
            }
            TaskState::Failed => (
                Group::YourTurn,
                first_line(&reason.unwrap_or_else(|| tr("ui.board.say.failed"))),
                Tone::Alert,
            ),
            TaskState::Interrupted => {
                (Group::YourTurn, tr("ui.board.say.interrupted"), Tone::Plain)
            }
            // One more agent waits for a slot, the others go on.
            TaskState::WaitingSlot if turn == Turn::Asked || !somebody_works(task) => (
                Group::Waiting,
                match waiting_slot.filter(|slot| !slot.is_empty()) {
                    Some(slot) => trf("ui.board.say.slot", &[("name", harness_name(slot))]),
                    None => tr("ui.board.say.slot_any"),
                },
                Tone::Plain,
            ),
            TaskState::Paused => (Group::Waiting, tr("ui.board.say.paused"), Tone::Plain),
            TaskState::PausedQuota => {
                (Group::Waiting, tr("ui.board.say.paused_quota"), Tone::Plain)
            }
            _ => match stall {
                Some(stall) => (Group::Moving, stall, Tone::Alert),
                None if held => (Group::Moving, tr("ui.board.say.concierge"), Tone::Plain),
                None => (Group::Moving, working(task), Tone::Plain),
            },
        }
    };

    let (done, progress) = progress(task, group);
    let snoozed = task
        .snoozed_at
        .filter(|_| task.snoozed_until.is_none_or(|until| until > now))
        .filter(|at| stays_aside(task, group, &yours, *at));
    let group = if snoozed.is_some() {
        Group::Snoozed
    } else {
        group
    };
    let started = card.and_then(|c| c.activity.started_at);
    let when = match group {
        Group::Finished => match days_before(over_at(task), now) {
            0 => trf(
                "ui.board.at",
                &[("time", viewmodel::local_clock(over_at(task)))],
            ),
            1 => tr("ui.list.yesterday"),
            _ => span(over_at(task), now),
        },
        Group::Snoozed => match task.snoozed_until {
            // The minute that has begun counts: "8 h" just after 8 hours were chosen.
            Some(until) => {
                let left = viewmodel::seconds_since(now, until) + 59;
                let left = viewmodel::format_span(left);
                trf("ui.board.snooze_left", &[("time", left)])
            }
            None => span(snoozed.unwrap_or(task.updated_at), now),
        },
        Group::YourTurn if your_turn.is_some() => span(yours[0].asked(now), now),
        Group::Closed => span(task.closed_at.unwrap_or(task.updated_at), now),
        Group::Moving => span(started.unwrap_or(task.created_at), now),
        // Nothing runs: a bare "24 s" would read as a stopwatch. Say when it was last written.
        Group::Later => {
            let minutes = viewmodel::seconds_since(task.updated_at, now) / 60;
            viewmodel::format_age(minutes.min(u32::MAX as u64) as u32)
        }
        _ => span(over_at(task), now),
    };
    Row {
        task: task.clone(),
        group,
        more: yours.len().saturating_sub(1),
        decision: yours.first().map(|d| (*d).clone()),
        sentence,
        tone,
        landed: landed.is_some(),
        done,
        progress,
        when,
    }
}

/// Put aside at `at`, and nothing new since: the run did not end meanwhile, and no agent asked
/// something else. A review or a plan asked again after a restart is not new.
fn stays_aside(task: &BoardTask, group: Group, yours: &[&Decision], at: Timestamp) -> bool {
    let asks_again = |d: &&Decision| {
        let gate = matches!(
            d.body,
            DecisionBody::DiffReview { .. } | DecisionBody::PlanReview { .. }
        );
        !gate && d.asked_at.is_some_and(|asked| asked > at)
    };
    matches!(group, Group::YourTurn | Group::Finished)
        && super::scene::work_end(task).is_none_or(|ended| ended <= at)
        && !yours.iter().any(asks_again)
}

fn span(from: Timestamp, now: Timestamp) -> String {
    viewmodel::format_span(viewmodel::seconds_since(from, now))
}

/// A task not started. A planned one starts by itself; the others wait for the human.
fn draft(task: &BoardTask, tasks: &[BoardTask]) -> (Group, String, Tone) {
    let blocker = task.blocked.then(|| {
        task.depends_on
            .iter()
            .filter_map(|id| tasks.iter().find(|t| &t.id == id))
            .find(|t| t.status != Some(ExecutionStatus::Succeeded))
            .map(|t| t.title.clone())
            .unwrap_or_default()
    });
    let (group, text) = match (&task.scheduled, blocker) {
        (Some(_), Some(title)) => (
            Group::Waiting,
            trf("ui.board.say.starts_after", &[("title", title)]),
        ),
        (Some(planned), None) => (
            Group::Waiting,
            trf(
                "ui.board.say.starts_at",
                &[("when", viewmodel::scheduled_when(planned.at))],
            ),
        ),
        (None, Some(title)) => (Group::Later, trf("ui.board.say.after", &[("title", title)])),
        // The name is the first line of the description: alone, it says nothing more.
        (None, None) if ["", task.title.trim()].contains(&task.description.trim()) => {
            (Group::Later, tr("ui.board.say.title_only"))
        }
        (None, None) => (
            Group::Later,
            last_words(&task.description).unwrap_or_else(|| tr("ui.board.say.described")),
        ),
    };
    (group, text, Tone::Plain)
}

/// The last line written in a description, without its Markdown marks: where the human left it.
/// `None` when it holds only pictures and code fences.
pub(super) fn last_words(description: &str) -> Option<String> {
    description
        .lines()
        .rev()
        .map(str::trim)
        .filter(|line| !line.starts_with("![") && !line.starts_with("```"))
        .map(|line| {
            let line = line.trim_start_matches(['#', '>', '-', '*', '+', ' ']);
            ["[ ] ", "[x] "]
                .iter()
                .find_map(|mark| line.strip_prefix(mark))
                .unwrap_or(line)
                .trim()
        })
        .find(|line| !line.is_empty())
        .map(str::to_owned)
}

/// What a running task does: the words of its agent, else its step, else its agents.
fn working(task: &BoardTask) -> String {
    if let Some(doing) = task.doing.as_ref().filter(|d| !d.text.trim().is_empty()) {
        return first_line(&doing.text);
    }
    if let Some(step) = task.progress.as_ref().and_then(|p| p.current.as_ref()) {
        return trf("ui.board.say.step", &[("name", step.clone())]);
    }
    match task.agents {
        0 => tr("ui.board.say.running"),
        n => trn("ui.board.say.agents", n),
    }
}

/// The quota name of a harness, as a name: `claude` gives "Claude".
pub(super) fn harness_name(quota: &str) -> String {
    let mut chars = quota.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

pub(super) fn first_line(text: &str) -> String {
    text.trim().lines().next().unwrap_or_default().to_owned()
}

/// Nothing is left to do in it: done or cancelled, closed or not.
pub fn is_finished(task: &BoardTask) -> bool {
    matches!(task.column, KanbanColumn::Done | KanbanColumn::Cancelled)
}

/// Closed, finished, or its work is already in the main branch: nobody expects more work there,
/// also when the Board still asks the human to close it.
pub fn is_over(task: &BoardTask) -> bool {
    let finished = is_finished(task) && !came_back(task);
    task.closed_at.is_some() || finished || landed::branch(task, None).is_some()
}

/// Git counted, and no file changed: an audit, an answer. No review nor pull request makes sense.
pub fn changed_nothing(task: &BoardTask) -> bool {
    task.glance
        .files
        .is_some_and(|files| files.exact && files.count == 0)
}
