//! Two versions of a file side by side, and what the human can do of them.

use std::sync::Arc;

use honeypot_client::WhichVersions;
use honeypot_core::team_view::{TeamMember, TeamView, VersionAction, VersionSide, VersionsView};
use honeypot_core::{RequestId, VersionChoice};
use honeypot_i18n::{tr, trf};

use super::names::{member_name, name_of, say_named, say_of};
use super::shared::leads;
use super::versions::{same_lines, title};
use crate::board::{agent_name, upper_first};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comparison {
    /// "Two versions of src/Speakers.tsx to choose from".
    pub title: String,
    /// "Écran and Service changed the same lines."
    pub detail: String,
    pub left: Side,
    pub right: Side,
    /// What the human can do. `None`: only reading, and `read_only` says why.
    pub settle: Option<Settle>,
    pub read_only: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Side {
    /// "Version of Écran".
    pub title: String,
    /// What its author said it did.
    pub said: Option<String>,
    /// Shared: a file may be long, and the screen draws often.
    pub lines: Arc<[CodeLine]>,
    /// The place of the widest line. `None`: no line.
    pub widest: Option<usize>,
    /// Why there is no text, or not all of it.
    pub note: Option<String>,
    /// The versions of the other agents that change the file, to read in its place.
    pub instead: Vec<Instead>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instead {
    /// "Version of Textes".
    pub label: String,
    pub which: WhichVersions,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeLine {
    pub text: String,
    /// The version both come from does not have it: drawn on green, after a "+".
    pub added: bool,
}

/// The gestures. None is better than the others: no button is the main one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settle {
    pub request: RequestId,
    /// "Keep the version of Écran", then the other one.
    pub keep: [Keep; 2],
    /// A supervisor reads what to keep of each.
    pub say: Option<Say>,
    /// Nobody leads any more: the human unites the file.
    pub unite: Option<Unite>,
    /// "The other version stays in its copy."
    pub kept: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keep {
    pub label: String,
    pub action: VersionAction,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Say {
    /// "Say what to keep": the button, and the name of the field.
    pub label: String,
    /// An example, in the empty field.
    pub example: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unite {
    /// "Unite it myself": the file opens in the editor ([`VersionAction::Unite`]).
    pub open: String,
    /// Once open: what to do in the editor, and "It is united" ([`VersionAction::United`]).
    pub opened: Option<(String, String)>,
    /// Instead of the buttons where no file can be edited.
    pub on_phone: String,
}

/// Two versions as the service sent them, with their lines worked out: once, off the UI thread.
/// What the screen says of them is cheap to ask again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadVersions {
    versions: VersionsView,
    lines: [Lines; 2],
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Lines {
    all: Arc<[CodeLine]>,
    widest: Option<usize>,
}

impl ReadVersions {
    pub fn new(versions: VersionsView) -> Self {
        Self {
            lines: [lines_of(&versions.left), lines_of(&versions.right)],
            versions,
        }
    }

    /// The request these versions wait for. `None`: they are only read.
    pub fn request(&self) -> Option<&RequestId> {
        self.versions.request.as_ref()
    }

    /// [`Comparison::title`] alone.
    pub fn title(&self) -> String {
        self.comparison(None, false).title
    }

    /// `view`: the team, to say who still works. `opened`: the human opened the marked file.
    pub fn comparison(&self, view: Option<&TeamView>, opened: bool) -> Comparison {
        told(&self.versions, self.lines.clone(), view, opened)
    }
}

/// [`ReadVersions::comparison`], for who asks once.
pub fn comparison(versions: &VersionsView, view: Option<&TeamView>, opened: bool) -> Comparison {
    let lines = [lines_of(&versions.left), lines_of(&versions.right)];
    told(versions, lines, view, opened)
}

fn told(
    versions: &VersionsView,
    [left_lines, right_lines]: [Lines; 2],
    view: Option<&TeamView>,
    opened: bool,
) -> Comparison {
    let names = [&versions.left, &versions.right].map(author);
    let settle = settle(versions, &names, opened);
    let [left, right] = names.clone();
    let [left_instead, right_instead] = instead(versions, view);
    Comparison {
        title: match &settle {
            Some(_) => title(&versions.path),
            None => trf("ui.team.compare.title", &[("path", versions.path.clone())]),
        },
        detail: match versions.request {
            Some(_) => same_lines(left, right),
            None => tr("ui.team.compare.detail"),
        },
        read_only: (settle.is_none()).then(|| read_only(versions, &names, view)),
        left: side(
            &versions.left,
            left_lines,
            names[0].as_deref(),
            left_instead,
        ),
        right: side(
            &versions.right,
            right_lines,
            names[1].as_deref(),
            right_instead,
        ),
        settle,
    }
}

/// `None`: what the run already has.
fn author(side: &VersionSide) -> Option<String> {
    let id = side.agent.as_deref()?;
    Some(agent_name(side.label.as_deref(), id))
}

/// What each side can show in its place. Only while reading: the human settles the two versions
/// they are asked about.
fn instead(versions: &VersionsView, view: Option<&TeamView>) -> [Vec<Instead>; 2] {
    let (Some(left), Some(right)) = (&versions.left.agent, &versions.right.agent) else {
        return Default::default();
    };
    let Some(view) = view.filter(|_| versions.request.is_none()) else {
        return Default::default();
    };
    let shared = view.shared.iter().map(|shared| &shared.file);
    let mut shared = shared.filter(|f| f.repo == versions.repo && f.path == versions.path);
    let agents = shared.next().map(|f| f.agents.as_slice());
    let agents = agents.unwrap_or_default().iter();
    let others: Vec<&String> = agents.filter(|id| *id != left && *id != right).collect();
    let show = |between: &dyn Fn(&str) -> (String, String)| -> Vec<Instead> {
        let choice = |id: &&String| Instead {
            label: say_named("ui.team.compare.version", &name_of(view, id)),
            which: WhichVersions::Shared {
                execution: versions.execution.clone(),
                repo: versions.repo.clone(),
                path: versions.path.clone(),
                between: Some(between(id)),
            },
        };
        others.iter().map(choice).collect()
    };
    [
        show(&|other| (other.to_owned(), right.clone())),
        show(&|other| (left.clone(), other.to_owned())),
    ]
}

/// The lines and the ranges are walked together: a long file has many of both.
fn lines_of(side: &VersionSide) -> Lines {
    let mut added: Vec<(u32, u32)> = side.added.iter().map(|r| (r.from, r.to)).collect();
    added.sort_unstable();
    let mut added = added.into_iter().peekable();
    let mut is_added = |line: u32| {
        while added.next_if(|(_, to)| *to < line).is_some() {}
        added.peek().is_some_and(|(from, _)| *from <= line)
    };
    let lines = side.text.as_deref().unwrap_or_default().lines();
    let lines: Vec<CodeLine> = (1u32..)
        .zip(lines)
        .map(|(number, text)| CodeLine {
            text: text.to_owned(),
            added: is_added(number),
        })
        .collect();
    let widest = lines.iter().enumerate();
    let widest = widest.max_by_key(|(_, line)| line.text.chars().count());
    Lines {
        widest: widest.map(|(ix, _)| ix),
        all: lines.into(),
    }
}

fn side(side: &VersionSide, lines: Lines, author: Option<&str>, instead: Vec<Instead>) -> Side {
    let note = if side.binary {
        Some("ui.team.compare.binary")
    } else if side.text.is_none() {
        Some("ui.team.compare.missing")
    } else if side.cut {
        Some("ui.team.compare.cut")
    } else if lines.all.is_empty() {
        Some("ui.team.compare.empty")
    } else {
        None
    };
    Side {
        title: match author {
            Some(name) => say_named("ui.team.compare.version", name),
            None => upper_first(&tr("team.version_of_run")),
        },
        said: (side.said.as_deref().map(str::trim))
            .filter(|said| !said.is_empty())
            .map(str::to_owned),
        lines: lines.all,
        widest: lines.widest,
        note: note.map(tr),
        instead,
    }
}

fn settle(versions: &VersionsView, names: &[Option<String>; 2], opened: bool) -> Option<Settle> {
    let request = versions.request.clone().filter(|_| versions.can_choose)?;
    let keep = |name: &Option<String>, action| Keep {
        label: match name {
            Some(name) => say_named("ui.team.compare.keep", name),
            None => tr("engine.human.keep_run"),
        },
        action,
    };
    let of = |name: &Option<String>| match name {
        Some(name) => say_named("ui.team.compare.of", name),
        None => tr("ui.team.compare.of_run"),
    };
    Some(Settle {
        request,
        keep: [
            keep(&names[0], VersionAction::Left),
            keep(&names[1], VersionAction::Right),
        ],
        say: versions.can_say.then(|| Say {
            label: tr("ui.team.compare.say"),
            example: trf(
                "ui.team.compare.say.example",
                &[("left", of(&names[0])), ("right", of(&names[1]))],
            ),
        }),
        unite: versions.can_unite.then(|| Unite {
            open: tr("ui.team.compare.unite"),
            opened: opened.then(|| {
                (
                    tr("ui.team.compare.unite.opened"),
                    tr("ui.team.compare.united"),
                )
            }),
            on_phone: tr("ui.team.compare.unite.on_phone"),
        }),
        kept: tr("ui.team.compare.kept"),
    })
}

/// "You kept the version of Service."
pub(super) fn chose(choice: &VersionChoice, names: &[Option<String>; 2]) -> String {
    let kept = |name: &Option<String>| match name {
        Some(name) => say_named("ui.team.compare.chose", name),
        None => tr("ui.team.compare.chose_run"),
    };
    match choice {
        VersionChoice::Left => kept(&names[0]),
        VersionChoice::Right => kept(&names[1]),
        VersionChoice::United { .. } => tr("ui.team.compare.chose_united"),
        VersionChoice::Say { text } => trf("ui.team.compare.said", &[("text", text.clone())]),
    }
}

/// Why there is nothing to choose.
fn read_only(
    versions: &VersionsView,
    names: &[Option<String>; 2],
    view: Option<&TeamView>,
) -> String {
    match &versions.choice {
        Some(choice) => return chose(choice, names),
        None if versions.request.is_some() => return tr("ui.team.compare.stopped"),
        None => {}
    }
    let Some(view) = view else {
        return tr("ui.team.compare.only_read");
    };
    let writes = |member: &&TeamMember| {
        let id = Some(&member.id);
        let theirs = id == versions.left.agent.as_ref() || id == versions.right.agent.as_ref();
        theirs && member.status.is_live()
    };
    let at_work: Vec<String> = view.agents.iter().filter(writes).map(member_name).collect();
    say_of("ui.team.compare.at_work", &at_work).unwrap_or_else(|| {
        tr(match leads(view) {
            true => "ui.team.compare.supervisor_unites",
            false => "ui.team.compare.later",
        })
    })
}
