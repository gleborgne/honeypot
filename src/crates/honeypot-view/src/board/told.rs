//! "What happened?": the text of the concierge, while it is written, once it is there, when it
//! cannot be, and when something happened since.

use honeypot_client::board::BoardTask;
use honeypot_client::{ClientError, WhatHappened};
use honeypot_i18n::{tr, trf, trn};
use jiff::Timestamp;

use super::Scene;
use super::scene::at_words;
use super::sentence::{full_stop, upper_first};

/// What the screen keeps of its question. It drops it when the person closes the text.
#[derive(Debug, Clone, PartialEq)]
pub enum Asked {
    /// `before`: the text already there, when it is asked again.
    Asking {
        before: Option<(WhatHappened, Timestamp)>,
    },
    /// With when it was written.
    Told(WhatHappened, Timestamp),
    Refused(ClientError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToldState {
    /// A small spinner may turn.
    Asking,
    Told,
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Told {
    pub state: ToldState,
    /// Markdown: a paragraph for each sentence, the titles of the tasks as `task:` links
    /// ([`crate::concierge::parse_task_link`]).
    pub text: String,
    /// "Written by the concierge, at 10:42".
    pub author: Option<String>,
    /// "Something happened since": beside "Write it again".
    pub changed: Option<String>,
    /// "Write it again". `None` while it is written.
    pub again: Option<String>,
    pub close: String,
}

/// `None` when the concierge is off: the question itself has no place on the screen.
pub fn told(asked: &Asked, scene: &Scene<'_>) -> Option<Told> {
    let empty = |state, text| Told {
        state,
        text,
        author: None,
        changed: None,
        again: None,
        close: tr("ui.board.story.close"),
    };
    let again = || Some(tr("ui.board.story.again"));
    let of = |happened: &WhatHappened, at: Timestamp| {
        let when = at_words(at, scene.now);
        let changed = scene.tasks.iter().any(|task| task.updated_at > at);
        Told {
            author: Some(trf("ui.board.story.by", &[("when", when)])),
            changed: changed.then(|| tr("ui.board.story.changed")),
            again: again(),
            ..empty(ToldState::Told, text(happened, scene.tasks))
        }
    };
    Some(match asked {
        Asked::Asking { before: None } => empty(ToldState::Asking, tr("ui.board.story.asking")),
        Asked::Asking {
            before: Some((happened, at)),
        } => Told {
            state: ToldState::Asking,
            changed: None,
            again: None,
            ..of(happened, *at)
        },
        Asked::Told(happened, at) => of(happened, *at),
        Asked::Refused(ClientError::ConciergeUnavailable(why))
            if ["off", "no_agent"].contains(&why.as_str()) =>
        {
            return None;
        }
        Asked::Refused(error) => Told {
            again: again(),
            ..empty(
                ToldState::Unavailable,
                full_stop(&upper_first(&error.to_string())),
            )
        },
    })
}

fn text(happened: &WhatHappened, tasks: &[BoardTask]) -> String {
    let lines = happened.lines.iter().map(|line| line.trim());
    let mut lines: Vec<String> = lines
        .filter(|line| !line.is_empty())
        .map(|line| linked(line, happened, tasks))
        .collect();
    if happened.left_out > 0 {
        let key = match lines.is_empty() {
            true => "ui.board.story.only_left_out",
            false => "ui.board.story.left_out",
        };
        lines.push(trn(key, happened.left_out));
    }
    if lines.is_empty() {
        return full_stop(&upper_first(&tr("ui.since.nothing")));
    }
    lines.join("\n\n")
}

/// The titles the sentence quotes, as links. Of two titles, the longest one first: one may start
/// with the other.
fn linked(line: &str, happened: &WhatHappened, tasks: &[BoardTask]) -> String {
    let known = tasks
        .iter()
        .filter(|task| happened.tasks.contains(&task.id));
    let mut known: Vec<&BoardTask> = known.filter(|t| !t.title.trim().is_empty()).collect();
    known.sort_by_key(|task| std::cmp::Reverse(task.title.len()));
    let mut out = String::new();
    let mut rest = line;
    'next: while !rest.is_empty() {
        for task in &known {
            let title = task.title.trim();
            if let Some(after) = rest.strip_prefix(title) {
                let project = task.projects.first().map_or("-", |p| p.as_str());
                let label = escaped(title);
                out.push_str(&format!("[{label}](task:{project}/{})", task.id));
                rest = after;
                continue 'next;
            }
        }
        let letter = rest.chars().next().map_or(0, char::len_utf8);
        out.push_str(&escaped(&rest[..letter]));
        rest = &rest[letter..];
    }
    out
}

/// The sentences are plain text: a title with a bracket or a star stays as it is.
fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for letter in text.chars() {
        if matches!(letter, '[' | ']' | '*' | '_' | '`' | '<' | '\\' | '#') {
            out.push('\\');
        }
        out.push(letter);
    }
    out
}
