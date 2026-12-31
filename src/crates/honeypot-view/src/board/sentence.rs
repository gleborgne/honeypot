//! The one sentence of a task: the first of these that exists.
//!
//! 1. what the human must decide, with its consequence, when nothing goes on without them;
//! 2. an alert: the task goes in circles, or an agent is stuck;
//! 3. a wait HoneyPot knows, when nobody works;
//! 4. the last useful result, unless the agent spoke long after it;
//! 5. the last sentence of the agent, in quotes, with who and when; once nobody works, the
//!    conclusion of the last report instead, unless the agent spoke long after it;
//! 6. what the agent does now.

use honeypot_client::board::BoardTask;
use honeypot_client::{Decision, DecisionBody, StallRule, VerdictKind};
use honeypot_core::projection::{Said, TaskGlance, WaitReason};
use honeypot_core::{AgentRunStatus, ExecutionStatus, KanbanColumn};
use honeypot_i18n::{tr, trf, trn};
use jiff::Timestamp;

use super::action::action_sentence;
use super::request::decision_text;
use super::results::{last_result, tests_text};
use super::scene::{agent_name, at_words, forgotten_points, waits_to_be_closed};
use super::{Group, Row, Scene, Tone, at_work};
use crate::agent_review::{self, Standing};
use crate::request_summary::{irreversible, permission_question};
use crate::team::team_sentence;
use crate::thread::{one_line, report_changed};
use crate::viewmodel::{self, QuickReview, quick_review_of};

/// The agent spoke this long after the last result: what it says is fresher.
const RESULT_KEEPS_MINUTES: i64 = 10;

/// The colour of a sentence.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mood {
    #[default]
    Plain,
    /// Amber: nothing goes on without the human.
    Yours,
    /// Red: something is wrong.
    Alert,
    /// Green: a result to be glad of.
    Good,
}

/// Which of the sentences it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SayKind {
    Decision,
    Alert,
    Wait,
    Result,
    /// The words of an agent, or its report: `quoted` says who and when.
    Said,
    Action,
    /// Where the task stands, when nothing more is known.
    State,
}

/// Whose words these are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quoted {
    pub who: String,
    pub at: Timestamp,
    /// "Dev, 1 min ago"; "Last words of Dev, at 10:24" when nobody works any more.
    pub words: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Say {
    pub kind: SayKind,
    pub mood: Mood,
    /// Drawn stronger, before `text`: "Going in circles:", "2 forgotten points ·".
    pub lead: Option<String>,
    pub text: String,
    /// One line, for the lists: complete by itself, `lead` included.
    pub short: String,
    pub quoted: Option<Quoted>,
}

impl Say {
    pub(super) fn plain(kind: SayKind, text: String) -> Self {
        Self {
            kind,
            mood: Mood::Plain,
            lead: None,
            short: text.clone(),
            text,
            quoted: None,
        }
    }

    /// `lead` and `text` in one line, for a place that has one style.
    pub fn whole(&self) -> String {
        match &self.lead {
            Some(lead) => format!("{lead} {}", self.text),
            None => self.text.clone(),
        }
    }
}

pub fn sentence(row: &Row, scene: &Scene<'_>) -> Say {
    let say = words(row, scene);
    // Put aside: it still says what it waits for, and calls for nobody.
    match row.group {
        Group::Snoozed => Say {
            mood: Mood::Plain,
            ..say
        },
        _ => say,
    }
}

fn words(row: &Row, scene: &Scene<'_>) -> Say {
    let task = &row.task;
    let glance = &task.glance;
    let cancelled = task.column == KanbanColumn::Cancelled;
    if task.closed_at.is_some() || task.status.is_none() || cancelled {
        return unstarted_or_closed(row);
    }
    // Its work is there: only the human can say that the task is over.
    if row.landed || waits_to_be_closed(row) {
        let outcome = super::synthesis::outcome(task).or_else(|| {
            let (text, _, changes) = conclusion(task)?;
            (changes == 0).then_some(text)
        });
        if let Some(text) = outcome {
            let mut say = Say::plain(SayKind::Result, text);
            say.text = format!("{} {}", say.text, state(row).text);
            return say;
        }
        return state(row);
    }
    if let Some((standing, phrase)) = agent_review::told(task, row.decision.as_ref()) {
        let (kind, mood) = match standing {
            Standing::Running => (SayKind::Action, Mood::Plain),
            _ => (SayKind::Decision, Mood::Yours),
        };
        return Say {
            mood,
            ..Say::plain(kind, phrase)
        };
    }
    if let Some(decision) = row.decision.as_ref().filter(|d| !d.agent_at_work) {
        return match team_sentence(task, decision) {
            Some(text) => Say {
                mood: Mood::Yours,
                ..Say::plain(SayKind::Decision, text)
            },
            None => decision_say(&row.task, decision),
        };
    }
    let finished = row.is_over() && row.group != Group::Closed;
    if !finished && let Some(alert) = alert(task, scene) {
        return alert;
    }
    if let Some(wait) = wait(row, scene) {
        return wait;
    }
    if finished {
        if task.column == KanbanColumn::Done
            && let Some(text) = super::synthesis::outcome(task)
        {
            return Say::plain(SayKind::Result, text);
        }
        return last_words(task, false, scene.now).unwrap_or_else(|| state(row));
    }
    let works = at_work(task) > 0;
    // It stopped, failed or is ready to review, and asks for nothing: what it obtained before
    // does not say that nobody works any more.
    if row.group == Group::YourTurn && !works {
        return state(row);
    }
    let said_at = glance.said.as_ref().map(|said| said.at);
    let result = last_result(glance).filter(|(at, _)| {
        said_at.is_none_or(|said| said.duration_since(*at).as_mins() <= RESULT_KEEPS_MINUTES)
    });
    result
        .map(|(_, say)| say)
        .or_else(|| said(glance, works, scene.now))
        .or_else(|| {
            let text = action_sentence(glance.action.as_ref()?, scene.now)?;
            Some(Say::plain(SayKind::Action, text))
        })
        .unwrap_or_else(|| state(row))
}

/// A draft, a planned task, a closed one: the row says it all.
fn unstarted_or_closed(row: &Row) -> Say {
    match row.group {
        Group::Waiting => Say::plain(SayKind::Wait, full_stop(&row.sentence)),
        _ => Say::plain(SayKind::State, row.sentence.clone()),
    }
}

/// What the row says when no glance helps: an older service, or a run that just began.
fn state(row: &Row) -> Say {
    Say {
        mood: match row.group {
            _ if row.tone == Tone::Alert => Mood::Alert,
            Group::YourTurn if at_work(&row.task) == 0 => Mood::Yours,
            _ => Mood::Plain,
        },
        ..Say::plain(SayKind::State, full_stop(&upper_first(&row.sentence)))
    }
}

/// The reason of a failure comes from the engine, written to follow something else.
pub(crate) fn upper_first(text: &str) -> String {
    let mut chars = text.trim_start().chars();
    let first = chars.next().into_iter().flat_map(char::to_uppercase);
    first.chain(chars).collect()
}

/// The text ends like a sentence.
pub(crate) fn full_stop(text: &str) -> String {
    let text = text.trim();
    // What is inside the last quotes may end the sentence too: « … done. »
    let inside = text.trim_end_matches(['»', '”', ' ']);
    match inside.chars().last() {
        Some('.' | '!' | '?' | '…' | ':') | None => text.to_owned(),
        Some(_) => format!("{text}."),
    }
}

// ---------------------------------------------------------------- what the human decides

fn decision_say(task: &BoardTask, decision: &Decision) -> Say {
    let (text, short) = match &decision.body {
        DecisionBody::Permission {
            command,
            reason,
            tool,
            input,
            ..
        } => {
            let question = permission_question(tool, input, command);
            // What cannot be undone comes before the words of the agent.
            let mut text = question.clone();
            if irreversible(tool, input) {
                text = format!("{text} {}", full_stop(&tr("ui.permission.irreversible")));
            }
            if !reason.trim().is_empty() {
                text = format!("{text} {}", full_stop(reason));
            }
            (text, question)
        }
        DecisionBody::DiffReview {
            unchanged: true, ..
        } if quick_review_of(&decision.body) == Some(QuickReview::Unchanged) => {
            let text = super::synthesis::review(task, decision);
            (text.clone(), text)
        }
        DecisionBody::DiffReview {
            summary, verdict, ..
        } => {
            let report = super::synthesis::result(task, Some(decision))
                .map(|_| super::synthesis::review(task, decision));
            let summary = report.as_ref().unwrap_or(summary);
            let ask = tr("ui.glance.review.ask");
            let join = |more: String| format!("{ask} {more}");
            let points = verdict.as_ref().map(|v| {
                let points = v.points.iter().map(|p| p.trim());
                points.filter(|p| !p.is_empty()).collect::<Vec<_>>()
            });
            match (verdict, points.unwrap_or_default().as_slice()) {
                (Some(v), points) if v.kind != VerdictKind::Approved => {
                    let short = join(trn("ui.glance.review.fixes_short", points.len().max(1)));
                    let text = match points.first() {
                        Some(point) => join(trf(
                            "ui.glance.review.first_fix",
                            &[
                                ("fixes", trn("ui.glance.review.fixes", points.len())),
                                ("point", full_stop(point)),
                            ],
                        )),
                        None => short.clone(),
                    };
                    (text, short)
                }
                (Some(_), _) => {
                    let short = join(tr("ui.glance.review.approved"));
                    (join_summary(&short, summary), short)
                }
                (None, _) => {
                    let (done, expects) = (work_done(task), tr("ui.glance.review.expects"));
                    let text = format!("{} {expects}", join_summary(&done, summary));
                    if task.latest_execution.as_ref() == Some(&decision.execution)
                        && let Some(outcome) = super::synthesis::outcome(task)
                    {
                        return Say {
                            mood: Mood::Yours,
                            short: format!("{ask} {outcome}"),
                            ..Say::plain(SayKind::Decision, format!("{outcome} {done} {expects}"))
                        };
                    }
                    (text, format!("{done} {expects}"))
                }
            }
        }
        _ => {
            let text = full_stop(&decision_text(decision));
            (text.clone(), text)
        }
    };
    let flow = |text: String| text.split_whitespace().collect::<Vec<_>>().join(" ");
    Say {
        mood: match decision.body {
            DecisionBody::StepFailure { .. } => Mood::Alert,
            _ => Mood::Yours,
        },
        short: flow(short),
        ..Say::plain(SayKind::Decision, flow(text))
    }
}

/// "The work is finished: 12 files changed.", and the check that fails, if one does: what the human
/// needs before they read it.
fn work_done(task: &BoardTask) -> String {
    let glance = &task.glance;
    let done = match glance.files.filter(|files| files.count > 0) {
        Some(files) => trn("ui.glance.review.done_files", files.count),
        None => tr("ui.glance.review.done"),
    };
    let tests = glance.tests.as_ref();
    match tests.filter(|tests| !tests.passed && tests.changes_since == 0) {
        Some(tests) => format!("{done} {}", full_stop(&tests_text(tests))),
        None => done,
    }
}

fn join_summary(start: &str, summary: &str) -> String {
    match summary.trim() {
        "" => start.to_owned(),
        summary => format!("{start} {}", full_stop(summary)),
    }
}

// ---------------------------------------------------------------- what goes wrong

fn alert(task: &BoardTask, scene: &Scene<'_>) -> Option<Say> {
    let first = scene.alerts(task).into_iter().next()?;
    let DecisionBody::StuckAlert { rule, details, .. } = &first.body else {
        return None;
    };
    let say = if *rule == StallRule::GoesInCircles {
        Say {
            lead: Some(tr("ui.stall.circles.lead")),
            short: trf(
                "ui.stall.circles",
                &[("reason", viewmodel::circles_short(details))],
            ),
            ..Say::plain(SayKind::Alert, viewmodel::circles_reason(details, true))
        }
    } else {
        let text = full_stop(&viewmodel::stall_sentence(*rule, details));
        Say::plain(SayKind::Alert, text)
    };
    Some(Say {
        mood: Mood::Alert,
        ..say
    })
}

// ---------------------------------------------------------------- who or what it waits for

/// Nobody works, and HoneyPot knows why.
fn wait(row: &Row, scene: &Scene<'_>) -> Option<Say> {
    let task = &row.task;
    if at_work(task) > 0 {
        return None;
    }
    let forgotten = forgotten_points(row);
    if forgotten > 0 {
        let points = trn("ui.glance.points.forgotten", forgotten);
        let why = tr(match (row.group, task.status) {
            _ if row.is_over() => "ui.glance.wait.nobody",
            (_, Some(ExecutionStatus::Interrupted | ExecutionStatus::Failed)) => {
                "ui.glance.wait.stopped"
            }
            (_, Some(ExecutionStatus::Paused)) => "ui.glance.wait.paused",
            _ => "ui.glance.wait.nobody",
        });
        return Some(Say {
            lead: Some(format!("{points} ·")),
            short: format!("{points} · {why}"),
            mood: match row.group {
                Group::YourTurn => Mood::Yours,
                _ => Mood::Plain,
            },
            ..Say::plain(SayKind::Wait, why)
        });
    }
    let reasons: Vec<WaitReason> = task.glance.agents.iter().filter_map(|a| a.wait).collect();
    let waits = |reason| reasons.contains(&reason);
    let mut agents = task.glance.agents.iter();
    let slot = agents.any(|a| a.status == AgentRunStatus::Queued) || waits(WaitReason::Slot);
    let text = if task.status == Some(ExecutionStatus::PausedQuota) || waits(WaitReason::Quota) {
        quota_text(row, scene)
    } else if matches!(row.group, Group::YourTurn | Group::Snoozed) {
        return None;
    } else if task.status == Some(ExecutionStatus::Paused) {
        tr("ui.glance.wait.paused_alone")
    } else if row.group == Group::Waiting {
        full_stop(&row.sentence)
    } else if waits(WaitReason::SignIn) {
        full_stop(&tr("ui.talk.state.waiting_sign_in"))
    } else if waits(WaitReason::Message) {
        full_stop(&tr("ui.talk.state.waiting_message"))
    } else if slot {
        full_stop(&tr("ui.board.say.slot_any"))
    } else if scene.concierge_looks(task) {
        tr("ui.board.say.concierge")
    } else {
        return None;
    };
    Some(Say::plain(SayKind::Wait, text))
}

/// The hour of its return is not known: the sentence does not give one.
fn quota_text(row: &Row, scene: &Scene<'_>) -> String {
    let card = scene.cards.iter().find(|card| card.id == row.task.id);
    let name = card
        .and_then(|card| card.activity.waiting_slot.as_deref())
        .filter(|name| !name.is_empty());
    match name {
        Some(name) => trf(
            "ui.glance.wait.quota_named",
            &[("name", super::row::harness_name(name))],
        ),
        None => tr("ui.glance.wait.quota"),
    }
}

// ---------------------------------------------------------------- what the agent said

/// What to know of a task from its agents: once nobody works, the conclusion of its report.
pub(super) fn last_words(task: &BoardTask, works: bool, now: Timestamp) -> Option<Say> {
    let report = conclusion(task).filter(|_| !works);
    let Some((text, at, changes)) = report else {
        return said(&task.glance, works, now);
    };
    let words = trf("ui.report.from", &[("when", at_words(at, now))]);
    let changed = report_changed(changes).unwrap_or_default();
    Some(Say {
        quoted: Some(Quoted {
            who: tr("ui.report.title"),
            at,
            words: viewmodel::join_meta([words, changed]),
        }),
        ..Say::plain(SayKind::Said, full_stop(&text))
    })
}

/// The conclusion of the report to read first, when it was published, and how many files changed
/// since. `None` when the agent spoke long after it: the report does not know what came next.
fn conclusion(task: &BoardTask) -> Option<(String, Timestamp, u32)> {
    let doc = super::synthesis::result(task, None)?;
    let at = doc.published_at?;
    let changes = doc.report.as_ref().map_or(0, |r| r.changes_since);
    let said = task.glance.said.as_ref();
    if said.is_some_and(|said| said.at.duration_since(at).as_mins() > RESULT_KEEPS_MINUTES) {
        return None;
    }
    let text = super::synthesis::editorial(task, None)
        .map(one_line)
        .unwrap_or_else(|| one_line(doc.report.as_ref().map_or(&doc.conclusion, |r| &r.summary)));
    (!text.is_empty()).then_some((text, at, changes))
}

fn said(glance: &TaskGlance, works: bool, now: Timestamp) -> Option<Say> {
    let said = glance.said.as_ref().filter(|s| !s.text.trim().is_empty())?;
    let text = trf("ui.glance.quote", &[("text", said.text.trim().to_owned())]);
    Some(Say {
        quoted: Some(quoted(said, works, now)),
        ..Say::plain(SayKind::Said, text)
    })
}

pub(crate) fn quoted(said: &Said, works: bool, now: Timestamp) -> Quoted {
    let who = agent_name(said.label.as_deref(), &said.agent);
    let minutes = viewmodel::seconds_since(said.at, now) / 60;
    let (key, when) = match works {
        true => (
            "ui.glance.said_by",
            viewmodel::format_age(minutes.min(u32::MAX as u64) as u32),
        ),
        false => ("ui.glance.last_said_by", at_words(said.at, now)),
    };
    Quoted {
        words: trf(key, &[("who", who.clone()), ("when", when)]),
        who,
        at: said.at,
    }
}
