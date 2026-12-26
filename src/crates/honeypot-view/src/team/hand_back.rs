//! What a finished agent gave back: its own words, and the files HoneyPot saw it change.

use honeypot_core::HandBack;
use honeypot_core::projection::HandBackRecord;
use honeypot_core::team_view::{TeamMember, TeamView};
use honeypot_i18n::{tr, trn};

use super::names::{member_name, say_named};
use crate::board::{at_words, full_stop, tests_text};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandBackCard {
    pub agent: String,
    /// "What Textes gave back".
    pub title: String,
    /// "at 10:55".
    pub at: String,
    pub lines: Vec<HandBackLine>,
    /// "2 files, seen by HoneyPot". `None`: it changed no file.
    pub files: Option<String>,
    /// Their paths, for who wants to know which. The last line may say how many more.
    pub paths: Vec<String>,
}

/// "Done", "Left", "Risk", "Tests", and what is said of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandBackLine {
    pub label: String,
    pub text: Vec<String>,
}

/// The last one first. The supervisor gives nothing back: the report of the task is its work.
pub fn hand_backs(view: &TeamView) -> Vec<HandBackCard> {
    let members = view.agents.iter().filter(|member| !member.leads);
    let mut found: Vec<(&TeamMember, &HandBackRecord)> = members
        .filter_map(|member| Some((member, member.hand_back.as_ref()?)))
        .collect();
    found.sort_by_key(|(_, record)| std::cmp::Reverse(record.at));
    let cards = found.into_iter();
    cards
        .map(|(member, record)| card(view, member, record))
        .collect()
}

fn card(view: &TeamView, member: &TeamMember, record: &HandBackRecord) -> HandBackCard {
    let hand_back = &record.hand_back;
    let count = hand_back.files.len() + hand_back.more_files as usize;
    let mut paths = hand_back.files.clone();
    if hand_back.more_files > 0 {
        paths.push(trn("ui.team.back.more_files", hand_back.more_files));
    }
    HandBackCard {
        agent: member.id.clone(),
        title: say_named("ui.team.back.title", &member_name(member)),
        at: at_words(record.at, view.now),
        lines: lines(hand_back),
        files: (count > 0).then(|| trn("ui.team.back.files", count)),
        paths,
    }
}

fn lines(hand_back: &HandBack) -> Vec<HandBackLine> {
    let line = |key: &str, text: Vec<String>| {
        (!text.is_empty()).then(|| HandBackLine {
            label: tr(key),
            text,
        })
    };
    let said = |texts: &[String]| -> Vec<String> { texts.iter().map(|t| full_stop(t)).collect() };
    let spoke = !hand_back.done.is_empty() || !hand_back.risks.is_empty();
    let left = match said(&hand_back.left) {
        // Said only by an agent that wrote something: else nobody knows.
        left if left.is_empty() && spoke => vec![tr("ui.team.back.nothing")],
        left => left,
    };
    let tests = hand_back.tests.iter();
    [
        line("ui.team.back.done", said(&hand_back.done)),
        line("ui.team.back.left", left),
        line("ui.team.back.risk", said(&hand_back.risks)),
        line(
            "ui.team.back.tests",
            tests.map(|t| full_stop(&tests_text(t))).collect(),
        ),
    ]
    .into_iter()
    .flatten()
    .collect()
}
