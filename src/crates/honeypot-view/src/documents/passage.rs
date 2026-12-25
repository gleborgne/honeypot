//! What a passage of a document leads to: what its links open, and the four things the human does
//! with the words they selected.

use std::borrow::Cow;

use honeypot_client::board::Author;
use honeypot_client::results::{Made, Reacted, Reaction, ReactionKind};
use honeypot_core::Actor;
use honeypot_core::batch::cut_text;
use honeypot_i18n::{tr, trf};

use crate::document_links::{link_code, linked_document};
use crate::thread::author_name;

/// What the service takes.
const MAX_QUOTE: usize = 2_000;
const MAX_TEXT: usize = 4_000;

/// Written by [`link_passages`]; a link of an agent has no such start.
const FILE: &str = "hp-file:";
const TEST: &str = "hp-test:";
const ITEM: &str = "hp-item:";
const DOCUMENT: &str = "hp-document:";

/// What a link of a document opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// Relative to the folder of the task.
    File {
        path: String,
        line: Option<u32>,
    },
    /// A test, by the file that has it.
    Test {
        path: String,
        name: String,
    },
    /// A tracked point.
    Item {
        document: String,
        id: String,
    },
    Document(String),
    Image(String),
    Web(String),
}

impl Target {
    /// What a click does: the tooltip, and what a screen reader says.
    pub fn hint(&self) -> String {
        let file = |path: &str| path.rsplit('/').next().unwrap_or(path).to_owned();
        match self {
            Self::File { path, line: None } => {
                trf("ui.document.open.file", &[("file", file(path))])
            }
            Self::File {
                path,
                line: Some(line),
            } => trf(
                "ui.document.open.line",
                &[("file", file(path)), ("line", line.to_string())],
            ),
            Self::Test { name, .. } => trf("ui.document.open.test", &[("name", name.clone())]),
            Self::Item { id, .. } => trf("ui.document.open.item", &[("id", id.clone())]),
            Self::Document(name) => trf("ui.document.open.document", &[("name", name.clone())]),
            Self::Image(_) => tr("ui.document.open.image"),
            Self::Web(_) => tr("ui.document.open.web"),
        }
    }
}

/// `text` (Markdown) with a link on what it names as code: `menu.tsx:48`, `F2` when it is one of
/// `items`, `plan#P2`, `tests/menu.rs::keeps_the_focus`. `document`: the one it is the text of.
pub fn link_passages<'a>(
    text: &'a str,
    document: &str,
    items: &[&str],
    documents: &[&str],
) -> Cow<'a, str> {
    link_code(text, &|written| {
        if items.contains(&written) {
            return Some(format!("{ITEM}{document}#{written}"));
        }
        if let Some(name) = linked_document(written, documents) {
            return Some(match written.split_once('#') {
                Some((_, id)) if !id.is_empty() && !id.contains([' ', ')']) => {
                    format!("{ITEM}{name}#{id}")
                }
                _ => format!("{DOCUMENT}{name}"),
            });
        }
        match in_code(written)? {
            Target::File { path, line } => Some(match line {
                Some(line) => format!("{FILE}{path}:{line}"),
                None => format!("{FILE}{path}"),
            }),
            Target::Test { path, name } => Some(format!("{TEST}{path}::{name}")),
            _ => None,
        }
    })
}

/// What a link opens, whoever wrote it. `None`: nothing safe, it stays without effect.
pub fn target(url: &str, documents: &[&str]) -> Option<Target> {
    let url = url.trim();
    if let Some(rest) = url.strip_prefix(ITEM) {
        let (document, id) = rest.split_once('#')?;
        return Some(Target::Item {
            document: document.to_owned(),
            id: id.to_owned(),
        });
    }
    if let Some(rest) = url.strip_prefix(TEST) {
        return in_code(rest);
    }
    if let Some(rest) = url.strip_prefix(FILE) {
        return file(rest);
    }
    if url.starts_with("https://") || url.starts_with("http://") {
        return Some(Target::Web(url.to_owned()));
    }
    if let Some(name) = linked_document(url, documents) {
        return Some(match url.split_once('#') {
            Some((_, id)) if !id.is_empty() => Target::Item {
                document: name.to_owned(),
                id: id.to_owned(),
            },
            _ => Target::Document(name.to_owned()),
        });
    }
    let path = url.replace('\\', "/");
    let ending = path.rsplit('.').next().unwrap_or_default().to_lowercase();
    if ["png", "jpg", "jpeg", "gif", "webp", "svg"].contains(&ending.as_str()) {
        return inside(&path).then_some(Target::Image(path));
    }
    in_code(url)
}

fn in_code(written: &str) -> Option<Target> {
    if let Some((path, name)) = written.split_once("::") {
        let Some(Target::File { path, line: None }) = file(path) else {
            return None;
        };
        let named = !name.is_empty() && !name.contains([' ', '(', ')', '<']);
        return named.then(|| Target::Test {
            path,
            name: name.to_owned(),
        });
    }
    file(written)
}

/// "src/menu.tsx", "menu.tsx:48", "menu.tsx:48:5", "src/menu.tsx#L48".
fn file(written: &str) -> Option<Target> {
    let written = written.trim().replace('\\', "/");
    let (path, line) = match written.split_once("#L").or_else(|| written.split_once(':')) {
        Some((path, place)) => {
            let digits: &str = place.split([':', '-']).next()?;
            (path, Some(digits.parse().ok().filter(|line| *line > 0)?))
        }
        None => (written.as_str(), None),
    };
    let name = path.rsplit('/').next()?;
    let (stem, ending) = name.rsplit_once('.')?;
    let letters = |text: &str| text.chars().all(|c| c.is_ascii_alphanumeric());
    let is_ending = (1..=6).contains(&ending.len())
        && letters(ending)
        && ending.starts_with(|c: char| c.is_ascii_alphabetic());
    // `list.len` and `e.g` look like a name with an ending: a folder or a line makes it a file.
    let sure = path.contains('/') || line.is_some() || is_known_ending(ending);
    (is_ending && sure && !(stem.is_empty() && !path.contains('/')) && inside(path)).then(|| {
        Target::File {
            path: path.trim_start_matches("./").to_owned(),
            line,
        }
    })
}

/// In the folder of the task, and nothing a link could not carry.
fn inside(path: &str) -> bool {
    !path.starts_with('/')
        && !path.contains([' ', '(', ')', '<', '>', '|', '*', '?', '"', ':', '{', '`'])
        && !path.split('/').any(|part| part == "..")
}

fn is_known_ending(ending: &str) -> bool {
    const KNOWN: [&str; 34] = [
        "rs", "ts", "tsx", "js", "jsx", "mjs", "cs", "cshtml", "razor", "css", "scss", "less",
        "html", "htm", "vue", "py", "go", "java", "kt", "swift", "dart", "rb", "php", "sql", "md",
        "json", "yml", "yaml", "toml", "xml", "txt", "ps1", "sh", "csproj",
    ];
    KNOWN.contains(&ending)
}

// ------------------------------------------------------------ the four gestures

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gesture {
    pub kind: ReactionKind,
    /// "Note it for me".
    pub label: String,
    /// "Goes to the notes of the task. No agent reads it."
    pub detail: String,
}

/// In the order of the menu. `author`: of the document; `agents`: an agent has worked on the task,
/// else nobody can be asked.
pub fn gestures(author: &Author, agents: bool) -> Vec<Gesture> {
    let all = [
        ReactionKind::Note,
        ReactionKind::Ask,
        ReactionKind::Review,
        ReactionKind::Point,
    ];
    let shown = all
        .into_iter()
        .filter(|kind| agents || *kind != ReactionKind::Ask);
    let gesture = |kind: ReactionKind| Gesture {
        kind,
        label: tr(label_key(kind)),
        detail: match (kind, agent_name(author)) {
            (ReactionKind::Note, _) => tr("ui.passage.note.detail"),
            (ReactionKind::Ask, None) => tr("ui.passage.ask.detail_plain"),
            (ReactionKind::Ask, Some(who)) => {
                let key = match author.live {
                    true => "ui.passage.ask.detail",
                    false => "ui.passage.ask.detail_later",
                };
                trf(key, &[("who", who)])
            }
            (ReactionKind::Review, _) => tr("ui.passage.review.detail"),
            (ReactionKind::Point, _) => tr("ui.passage.point.detail"),
        },
    };
    shown.map(gesture).collect()
}

fn label_key(kind: ReactionKind) -> &'static str {
    match kind {
        ReactionKind::Note => "ui.passage.note",
        ReactionKind::Ask => "ui.passage.ask",
        ReactionKind::Review => "ui.passage.review",
        ReactionKind::Point => "ui.passage.point",
    }
}

fn agent_name(author: &Author) -> Option<String> {
    matches!(author.actor, Actor::Agent(_)).then(|| author_name(author))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GestureForm {
    /// "Ask Dev to clarify".
    pub title: String,
    /// Inside the empty field.
    pub placeholder: String,
    /// The dark button.
    pub send: String,
    /// "Another gesture".
    pub change: String,
}

pub fn gesture_form(kind: ReactionKind, author: &Author) -> GestureForm {
    let who = agent_name(author);
    let (title, send) = match (kind, who) {
        (ReactionKind::Ask, Some(who)) => (
            trf("ui.passage.ask.title", &[("who", who.clone())]),
            trf("ui.passage.ask.send", &[("who", who)]),
        ),
        (ReactionKind::Ask, None) => (tr(label_key(kind)), tr("ui.passage.ask.send_plain")),
        _ => (tr(label_key(kind)), tr("ui.passage.add")),
    };
    GestureForm {
        title,
        placeholder: tr(match kind {
            ReactionKind::Ask => "ui.passage.placeholder.ask",
            _ => "ui.passage.placeholder.comment",
        }),
        send,
        change: tr("ui.passage.change"),
    }
}

/// What to send, or what to correct first, already worded.
pub fn reaction(
    kind: ReactionKind,
    version: u32,
    quote: &str,
    text: &str,
) -> Result<Reaction, String> {
    let text = text.trim();
    if quote.trim().is_empty() {
        return Err(tr("ui.passage.fault.nothing_selected"));
    }
    if kind == ReactionKind::Ask && text.is_empty() {
        return Err(tr("ui.passage.fault.no_question"));
    }
    if text.chars().count() > MAX_TEXT {
        let max = [("max", MAX_TEXT.to_string())];
        return Err(trf("ui.passage.fault.too_long", &max));
    }
    Ok(Reaction {
        kind,
        version,
        quote: cut_text(quote, MAX_QUOTE),
        text: (!text.is_empty()).then(|| text.to_owned()),
    })
}

/// Where "See" goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum See {
    Notes,
    Conversation,
    Review,
    Points,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Confirmed {
    /// "Note kept in “Notes” of the task".
    pub text: String,
    pub see: String,
    pub place: See,
    /// "Undo". `None` once it left.
    pub undo: Option<String>,
    /// What to say after "Undo": what it removed.
    pub undone: String,
    /// What "Undo" sends back.
    pub made: Made,
}

pub fn confirmed(kind: ReactionKind, reacted: &Reacted) -> Confirmed {
    let who = reacted.to.as_ref().map(author_name);
    let number = reacted.number.map(|n| n.to_string());
    let (text, place) = match kind {
        ReactionKind::Note => (tr("ui.passage.done.note"), See::Notes),
        ReactionKind::Ask => (
            match who {
                Some(who) => trf("ui.passage.done.ask", &[("who", who)]),
                None => tr("ui.passage.done.ask_plain"),
            },
            See::Conversation,
        ),
        ReactionKind::Review => (tr("ui.passage.done.review"), See::Review),
        ReactionKind::Point => (
            match &number {
                Some(n) => trf("ui.passage.done.point", &[("n", n.clone())]),
                None => tr("ui.passage.done.point_plain"),
            },
            See::Points,
        ),
    };
    Confirmed {
        text,
        see: tr("ui.passage.see"),
        place,
        undo: reacted.can_undo.then(|| tr("ui.stall.circles.undo")),
        undone: tr(match kind {
            ReactionKind::Note => "ui.passage.undone.note",
            ReactionKind::Ask => "ui.passage.undone.ask",
            ReactionKind::Review => "ui.passage.undone.review",
            ReactionKind::Point => "ui.passage.undone.point",
        }),
        made: reacted.made.clone(),
    }
}
