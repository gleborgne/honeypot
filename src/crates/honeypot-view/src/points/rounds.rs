//! A point alone: the request, then each round with its answer, its proof and what the human
//! thought of it.

use std::borrow::Cow;

use honeypot_core::projection::{PointAnswer, PointRound, PointState, PointView, TaskPoint};
use honeypot_core::{Actor, ItemStatus, PrivatePoint, TaskId};
use honeypot_i18n::{tr, trf, trn};
use jiff::Timestamp;

use super::gestures::{Gestures, private_gestures, with_sending};
use super::list::{PointKey, Sight, leaves, stopped_words};
use super::place::{PlaceWords, place_words};
use super::words::{
    Picture, agent_of, drop_reason, pictures, point_name, private_word, said, some_agent,
    state_word, title, who, worded,
};
use crate::board::{at_words, span_words};
use crate::thread::excerpt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenPoint {
    pub key: PointKey,
    /// "Point 14"; "For me" for a private one.
    pub title: String,
    /// The title of its task, under it.
    pub task: String,
    pub state: String,
    /// "Your request", above the text.
    pub asked: String,
    /// "You, yesterday at 17:02".
    pub asked_at: String,
    /// Markdown, as it was written.
    pub text: String,
    /// Its title, on the line above, is all of it: a screen that shows both says it once.
    pub titled: bool,
    pub pictures: Vec<Picture>,
    pub place: Option<PlaceWords>,
    /// Oldest first. Empty: nobody received it yet.
    pub rounds: Vec<Round>,
    /// Why it is closed without a good answer: "Dropped: the client keeps it".
    pub ended: Option<String>,
    /// The task that took it, to open.
    pub moved_to: Option<TaskId>,
    pub leaves: Option<String>,
    pub gestures: Gestures,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Round {
    /// "Round 1".
    pub title: String,
    /// "Sent to Dev, yesterday at 17:02"; `None` when an agent took it by itself.
    pub sent: Option<String>,
    pub answer: Option<Answer>,
    /// Where it is while there is no answer: "Dev has been working on it for 6 min".
    pub waiting: Option<String>,
    pub opinion: Option<Opinion>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// "Dev, yesterday at 17:20".
    pub head: String,
    /// "Answer from Dev", for a screen that gives it a title of its own.
    pub title: String,
    /// Markdown. Never empty: "it is done" when the agent gave no word.
    pub text: String,
    /// "Proof", and its Markdown: pictures, commands, links.
    pub proof: Option<(String, String)>,
    pub pictures: Vec<Picture>,
    /// "Reviewed by Reader": another agent looked at it.
    pub checked: Option<String>,
}

/// What the human thought of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opinion {
    pub good: bool,
    /// "You, yesterday at 18:02: to do again."
    pub text: String,
    /// Markdown.
    pub note: Option<String>,
}

pub fn open_point(sight: &Sight<'_>, point: &PointView) -> OpenPoint {
    let task = sight.task;
    let key = PointKey::Shared(point.id);
    let found = sight.relocated(&key);
    let rounds = rounds_of(point);
    let last = rounds.len().saturating_sub(1);
    let of = |(n, one): (usize, &PointRound)| round(sight, point, n, one, n == last);
    OpenPoint {
        title: point_name(point.number),
        task: task.title.clone(),
        state: state_word(point.state),
        asked: tr("ui.points.ask"),
        asked_at: signed(who(task, &Actor::Human), point.created_at, sight.now),
        text: point.text.clone(),
        titled: title(&point.text) == point.text.trim(),
        pictures: pictures(&point.text),
        place: (point.place.as_ref()).map(|place| place_words(task, place, found)),
        rounds: rounds.iter().enumerate().map(of).collect(),
        ended: ended(sight, point),
        moved_to: point.moved_to.clone(),
        leaves: leaves(point),
        gestures: with_sending(task, point, sight.route),
        key,
    }
}

pub fn open_private(sight: &Sight<'_>, point: &PrivatePoint) -> OpenPoint {
    let task = sight.task;
    let key = PointKey::Private(point.id.clone());
    let found = sight.relocated(&key);
    OpenPoint {
        title: private_word(),
        task: task.title.clone(),
        state: private_word(),
        asked: private_word(),
        asked_at: signed(who(task, &Actor::Human), point.at, sight.now),
        text: point.text.clone(),
        titled: title(&point.text) == point.text.trim(),
        pictures: pictures(&point.text),
        place: (point.place.as_ref()).map(|place| place_words(task, place, found)),
        rounds: Vec::new(),
        ended: None,
        moved_to: None,
        leaves: None,
        gestures: private_gestures(),
        key,
    }
}

/// "Dev, yesterday at 17:20".
fn signed(who: String, at: Timestamp, now: Timestamp) -> String {
    trf(
        "ui.points.when",
        &[("who", who), ("when", at_words(at, now))],
    )
}

fn ended(sight: &Sight<'_>, point: &PointView) -> Option<String> {
    if point.state != PointState::Dropped {
        return None;
    }
    if let Some(moved) = sight.moved(point) {
        return Some(moved);
    }
    Some(match drop_reason(point) {
        Some(why) => trf("ui.points.dropped.said", &[("text", excerpt(why))]),
        None => state_word(PointState::Dropped),
    })
}

/// The rounds of a point. An older service sends none: what its list says is one round.
pub(super) fn rounds_of(point: &TaskPoint) -> Cow<'_, [PointRound]> {
    if !point.rounds.is_empty() {
        return Cow::Borrowed(&point.rounds);
    }
    let answered = point.item.log.iter().rfind(|entry| {
        matches!(entry.by, Actor::Agent(_)) && entry.status.is_some_and(ItemStatus::is_handled)
    });
    let Some(entry) = answered else {
        return Cow::Borrowed(&[]);
    };
    Cow::Owned(vec![PointRound {
        execution: point.submitted.clone(),
        worker: point.item.agent.clone(),
        answer: entry.status.map(|status| PointAnswer {
            at: entry.at,
            by: entry.by.clone(),
            status,
            text: entry.text.clone(),
            checked_by: None,
        }),
        ..PointRound::default()
    }])
}

fn round(sight: &Sight<'_>, point: &PointView, n: usize, round: &PointRound, last: bool) -> Round {
    let answer = round.answer.as_ref().map(|said| answer(sight, said));
    let open = last && answer.is_none() && round.opinion.is_none();
    Round {
        title: trn("ui.points.round.title", n + 1),
        sent: sent(sight, round),
        answer,
        waiting: open.then(|| waiting(sight, point, round)).flatten(),
        opinion: round.opinion.as_ref().map(|opinion| {
            let you = signed(who(sight.task, &Actor::Human), opinion.at, sight.now);
            let word = tr(match opinion.good {
                true => "ui.points.opinion.good",
                false => "ui.points.opinion.redo",
            });
            Opinion {
                good: opinion.good,
                text: said(you, word),
                note: worded(opinion.note.as_deref()).map(str::to_owned),
            }
        }),
    }
}

fn sent(sight: &Sight<'_>, round: &PointRound) -> Option<String> {
    let when = at_words(round.sent_at?, sight.now);
    let to = round.agent.as_deref();
    Some(match to {
        Some(agent) => {
            let who = crate::board::agent_label(sight.task, agent);
            trf("ui.points.sent_to", &[("who", who), ("when", when)])
        }
        None => trf("ui.points.launched", &[("when", when)]),
    })
}

fn waiting(sight: &Sight<'_>, point: &PointView, round: &PointRound) -> Option<String> {
    let who = || some_agent(sight.task, Some(round));
    match point.state {
        PointState::Sent => Some(tr("ui.points.unread")),
        PointState::ToResume => Some(stopped_words(sight, point)),
        PointState::Doing => Some(match round.started_at {
            Some(at) => match span_words(at, sight.now) {
                Some(span) => trf("ui.points.working", &[("who", who()), ("span", span)]),
                None => trf("ui.points.working.plain", &[("who", who())]),
            },
            None => trf("ui.points.received", &[("who", who())]),
        }),
        _ => None,
    }
}

fn answer(sight: &Sight<'_>, given: &PointAnswer) -> Answer {
    let name = who(sight.task, &given.by);
    let words = worded(given.text.as_deref());
    let (text, proof) = words.map_or((None, None), answer_and_proof);
    let silent = || {
        tr(match given.status {
            ItemStatus::Dropped => "ui.points.answer.dropped",
            _ => "ui.points.no_words",
        })
    };
    let proof = proof.map(|proof| (tr("ui.points.proof"), proof.to_owned()));
    Answer {
        head: signed(name.clone(), given.at, sight.now),
        title: trf("ui.points.answer", &[("who", name)]),
        text: text.map_or_else(silent, str::to_owned),
        proof,
        pictures: words.map(pictures).unwrap_or_default(),
        checked: (given.checked_by.as_ref())
            .map(|by| trf("ui.points.checked_by", &[("who", who(sight.task, by))])),
    }
}

/// An answer is one text. Its proof is what follows the first paragraph, when it shows
/// something: a picture, a command, a link. Without that nothing is called a proof.
fn answer_and_proof(text: &str) -> (Option<&str>, Option<&str>) {
    let shows = |part: &str| part.contains(['`']) || part.contains("](");
    if let Some((first, rest)) = split_paragraph(text)
        && shows(rest)
    {
        return (Some(first), Some(rest));
    }
    match text.starts_with("![") {
        // A picture, and nothing said about it.
        true => (None, Some(text)),
        false => (Some(text), None),
    }
}

/// The first paragraph, and what follows. `None` when there is one only, or when the text opens
/// with a block of code, that a cut would break.
fn split_paragraph(text: &str) -> Option<(&str, &str)> {
    let text = text.trim();
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        if line.trim_start().starts_with("```") || line.trim_start().starts_with("~~~") {
            return None;
        }
        if line.trim().is_empty() {
            return Some((text[..at].trim_end(), text[at..].trim()));
        }
        at += line.len();
    }
    None
}

/// What an answer says on one line, without its proof.
pub(super) fn first_words(text: &str) -> String {
    let words = answer_and_proof(text).0.map(excerpt);
    words
        .filter(|words| !words.is_empty())
        .unwrap_or_else(|| tr("ui.points.no_words"))
}

/// The agent whose answer waits for the human, for a title: "Dev".
pub fn answered_by(sight: &Sight<'_>, point: &PointView) -> Option<String> {
    let rounds = rounds_of(point);
    let last = rounds.last()?;
    match &last.answer {
        Some(answer) => Some(who(sight.task, &answer.by)),
        None => agent_of(sight.task, last),
    }
}
