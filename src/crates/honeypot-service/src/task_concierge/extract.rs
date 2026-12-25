//! What a small job reads of a batch: a few passages of the journals, never the code nor the
//! output of the tools, and never what the human keeps for themself.

use std::collections::VecDeque;
use std::fmt::Write as _;

use honeypot_core::batch::{BatchFacts, BatchOutcome, Word};
use honeypot_core::projection::{BatchEntry, TaskState};
use honeypot_core::{Actor, ItemRecord};

use super::size::chars;

/// Longest extract, in characters.
pub(super) const MAX_EXTRACT: usize = 16_000;
/// Longest request, and how many: the first one and the latest ones.
pub(super) const REQUEST: usize = 1_500;
const REQUESTS: usize = 3;
const TITLE: usize = 200;
const DOCUMENT_SUMMARY: usize = 300;
const ITEM_NOTE: usize = 220;
/// The documents and the items, together.
const CHANGES: usize = 2_000;
/// A message on the way, and all of them.
const WORD: usize = 400;
const WORDS: usize = 5_000;
const LAST_WORD: usize = 5_000;

/// The parts of an extract, already chosen.
pub(super) struct Extract {
    pub title: String,
    pub interrupted: bool,
    pub requests: Vec<String>,
    /// `plan "Title" v2: summary`.
    pub documents: Vec<String>,
    /// `Title done: note`.
    pub items: Vec<String>,
    /// What the agents said on the way, oldest first.
    pub words: Vec<String>,
    pub last: String,
}

impl Extract {
    /// `requests`: those of the batch, as long as they are.
    pub fn of(
        state: &TaskState,
        entry: &BatchEntry,
        requests: Vec<String>,
        words: &[Word],
    ) -> Self {
        // What the agent in charge said last; without one, the last of anybody.
        let last = words
            .iter()
            .rposition(|w| w.chief)
            .or(words.len().checked_sub(1));
        let way = words.iter().enumerate();
        let way = way.filter(|(at, _)| Some(*at) != last);
        Self {
            title: state
                .record
                .as_ref()
                .map_or_else(String::new, |r| r.title.clone()),
            interrupted: entry.outcome == BatchOutcome::Interrupted,
            requests,
            documents: documents(state, &entry.facts),
            items: items(state, entry),
            words: way.map(|(_, w)| w.text.clone()).collect(),
            last: last.map_or_else(String::new, |at| words[at].text.clone()),
        }
    }

    /// Whether an agent asks something in its last messages.
    pub fn asks(&self) -> bool {
        self.last.contains('?') || self.words.iter().rev().take(5).any(|w| w.contains('?'))
    }

    /// Never more than [`MAX_EXTRACT`] characters.
    pub fn write(&self) -> String {
        let mut head = format!("# Task\n{}\n", line(&self.title, TITLE));
        if self.interrupted {
            head.push_str(
                "\n# How it ended\ninterrupted: the work was stopped before its end (by the \
                 person, a quota or an error)\n",
            );
        }
        let mut requests: Vec<&String> = self.requests.iter().collect();
        if requests.len() > REQUESTS {
            requests.drain(1..=requests.len() - REQUESTS);
        }
        let requests: Vec<String> = requests.iter().map(|r| middle_out(r, REQUEST)).collect();
        if !requests.is_empty() {
            let _ = write!(
                head,
                "\n# Request of the person\n{}\n",
                requests.join("\n---\n")
            );
        }
        let mut left = CHANGES;
        for (title, lines) in [
            ("Documents published", &self.documents),
            ("Items closed", &self.items),
        ] {
            section(&mut head, title, first(lines, &mut left));
        }
        let mut tail = String::new();
        if !self.last.is_empty() {
            let last = middle_out(&self.last, LAST_WORD);
            let _ = write!(tail, "\n# Last message of the agent\n{last}\n");
        }
        // The titles of the sections take some room too.
        let room = MAX_EXTRACT.saturating_sub(chars(&head) + chars(&tail) + 100);
        let words = latest(&self.words, room.min(WORDS));
        section(
            &mut head,
            "What the agents said on the way, oldest first",
            words,
        );
        head + &tail
    }
}

fn section(out: &mut String, title: &str, lines: Vec<String>) {
    if lines.is_empty() {
        return;
    }
    let _ = writeln!(out, "\n# {title}");
    for line in lines {
        let _ = writeln!(out, "- {line}");
    }
}

/// The first lines that fit in `left`, which goes down.
fn first(lines: &[String], left: &mut usize) -> Vec<String> {
    let mut out = Vec::new();
    for line in lines {
        let size = chars(line) + 3;
        if size > *left {
            break;
        }
        *left -= size;
        out.push(line.clone());
    }
    out
}

/// The latest messages that fit in `room`, oldest first.
fn latest(words: &[String], room: usize) -> Vec<String> {
    let mut out = VecDeque::new();
    let mut left = room;
    for word in words.iter().rev() {
        let word = line(word, WORD);
        let size = chars(&word) + 3;
        if size > left {
            break;
        }
        left -= size;
        out.push_front(word);
    }
    out.into()
}

fn documents(state: &TaskState, facts: &BatchFacts) -> Vec<String> {
    let documents = facts.documents.iter().map(|d| {
        let known = state.documents.get(&d.name);
        let summary = known.filter(|k| k.version == d.version);
        let summary = summary.map_or("", |k| k.summary.as_str());
        let kind = serde_json::to_value(d.kind).ok();
        let kind = kind.as_ref().and_then(|k| k.as_str()).unwrap_or("document");
        let title = line(&d.title, TITLE);
        let summary = line(summary, DOCUMENT_SUMMARY);
        format!("{kind} \"{title}\" v{}: {summary}", d.version)
    });
    documents.collect()
}

/// The items and the points an agent closed during the batch, with its note.
fn items(state: &TaskState, entry: &BatchEntry) -> Vec<String> {
    let documents = state.documents.values().flat_map(|d| &d.items);
    let points = state.record.iter().flat_map(|r| &r.points);
    let all = documents.chain(points.map(|p| &p.item));
    all.filter_map(|item| closed(item, entry)).collect()
}

fn closed(item: &ItemRecord, entry: &BatchEntry) -> Option<String> {
    let mut during = item.log.iter().rev().filter(|e| {
        // A comment of the human is not for the small agent.
        matches!(e.by, Actor::Agent(_)) && entry.started_at <= e.at && e.at <= entry.ended_at
    });
    let last = during.find(|e| e.status.is_some())?;
    let status = last.status.filter(|s| s.is_handled())?;
    let title = line(&item.title, TITLE);
    let note = line(last.text.as_deref().unwrap_or_default(), ITEM_NOTE);
    Some(format!("{title} {}: {note}", status.as_str()))
}

/// One line of at most `max` characters.
pub(super) fn line(text: &str, max: usize) -> String {
    middle_out(&text.replace(['\n', '\r'], " "), max)
}

/// `text`, its middle left out when it is longer than `max` characters: a message says what it is
/// about first, and what is left to do last.
pub(super) fn middle_out(text: &str, max: usize) -> String {
    const GAP: &str = " […] ";
    let text = text.trim();
    let size = chars(text);
    if size <= max {
        return text.to_owned();
    }
    let room = max.saturating_sub(chars(GAP));
    let (start, end) = (room * 2 / 3, room - room * 2 / 3);
    let start: String = text.chars().take(start).collect();
    let end: String = text.chars().skip(size - end).collect();
    start + GAP + &end
}

#[cfg(test)]
mod tests {
    use super::*;

    fn extract() -> Extract {
        Extract {
            title: "Speed up\nthe site".to_owned(),
            interrupted: false,
            requests: vec!["Cache the pages".to_owned()],
            documents: Vec::new(),
            items: Vec::new(),
            words: vec!["I read the code.".to_owned()],
            last: "The cache works.".to_owned(),
        }
    }

    #[test]
    fn a_short_batch_is_there_in_full() {
        let text = extract().write();
        assert_eq!(
            text,
            "# Task\nSpeed up the site\n\n# Request of the person\nCache the pages\n\n\
             # What the agents said on the way, oldest first\n- I read the code.\n\n\
             # Last message of the agent\nThe cache works.\n"
        );
    }

    #[test]
    fn the_longest_batch_stays_under_the_limit_and_keeps_the_end() {
        let long = |c: char| c.to_string().repeat(9_000);
        let mut requests: Vec<String> = vec![long('r'); 10];
        requests[9] = "the last request".to_owned();
        let mut words = vec![long('w'); 60];
        words.push("the last step".to_owned());
        let extract = Extract {
            title: long('t'),
            interrupted: true,
            requests,
            documents: vec!["d".repeat(500); 30],
            items: vec!["é".repeat(400); 30],
            words,
            last: long('l') + " the end",
        };
        let text = extract.write();
        assert!(chars(&text) <= MAX_EXTRACT, "{}", chars(&text));
        for part in [
            "interrupted:",
            "the last request",
            "the last step",
            " the end",
        ] {
            assert!(text.contains(part), "{part}");
        }
    }

    #[test]
    fn only_the_last_messages_can_ask() {
        let mut e = extract();
        assert!(!e.asks());
        e.words = vec!["Which one?".to_owned()];
        assert!(e.asks());
        e.words.extend(vec!["I go on.".to_owned(); 5]);
        assert!(!e.asks());
    }

    #[test]
    fn a_long_text_loses_its_middle() {
        let text = middle_out(&("a".repeat(100) + &"z".repeat(100)), 50);
        assert_eq!(chars(&text), 50);
        assert!(text.starts_with("aaa") && text.ends_with("zzz"), "{text}");
        assert_eq!(middle_out(" short ", 50), "short");
    }
}
