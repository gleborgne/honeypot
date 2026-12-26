//! What a note of the small window becomes: a point on a task, or a new task in a project.

use honeypot_client::Links;
use honeypot_client::api::NO_PROJECT;
use honeypot_client::board::BoardTask;
use honeypot_client::link::LinkView;
use honeypot_core::{MachineId, ProjectId, TaskId};
use honeypot_i18n::{tr, trf};
use jiff::Timestamp;

use crate::machines::{self, Look};
use crate::points::For;

/// The two choices. Never remembered from one note to the next.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Point,
    Task,
}

impl Mode {
    pub fn other(self) -> Self {
        match self {
            Self::Point => Self::Task,
            Self::Task => Self::Point,
        }
    }
}

pub fn any_open(tasks: &[BoardTask]) -> bool {
    tasks.iter().any(|task| task.closed_at.is_none())
}

/// The choice the window opens on: that of the words kept, else a point, unless no task is open.
pub fn opening_mode(draft: Option<Mode>, tasks: &[BoardTask]) -> Mode {
    draft.unwrap_or(if any_open(tasks) {
        Mode::Point
    } else {
        Mode::Task
    })
}

/// Who the note is for: words kept stay for whom they were written, whatever was chosen since for
/// other notes.
pub fn opening_reader(draft: Option<For>, last_private: bool) -> For {
    draft.unwrap_or(match last_private {
        true => For::Me,
        false => For::Task,
    })
}

/// The task of a note cannot take it any more. It is never replaced by another one without a word:
/// the human chooses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LostTask {
    /// In place of its name: "Choose a task".
    pub ask: String,
    pub why: String,
}

/// `None`: the task is open, or the tasks are not read yet.
pub fn lost_task(tasks: &[BoardTask], task: Option<&TaskId>) -> Option<LostTask> {
    let task = task.filter(|_| !tasks.is_empty())?;
    let why = match tasks.iter().find(|one| one.id == *task) {
        Some(one) if one.closed_at.is_none() => return None,
        Some(_) => "ui.quick_note.lost.closed",
        None => "ui.quick_note.lost.missing",
    };
    Some(LostTask {
        ask: tr("ui.quick_note.lost.ask"),
        why: tr(why),
    })
}

/// Where a new task goes. No project: on this computer, in none.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Spot {
    /// `None`: this computer.
    pub machine: Option<MachineId>,
    pub project: Option<ProjectId>,
}

impl Spot {
    pub fn links(&self) -> Links {
        self.project.iter().cloned().collect::<Vec<_>>().into()
    }
}

/// The projects of one machine.
#[derive(Debug, Clone, Default)]
pub struct Shelf {
    /// `None`: this computer.
    pub machine: Option<MachineId>,
    /// Its name; empty for this computer.
    pub name: String,
    /// Why nothing can be made there now.
    pub trouble: Option<String>,
    pub projects: Vec<(ProjectId, String)>,
}

impl Shelf {
    fn has(&self, spot: &Spot) -> bool {
        self.machine == spot.machine
            && spot
                .project
                .as_ref()
                .is_some_and(|id| self.projects.iter().any(|(p, _)| p == id))
    }
}

/// What is wrong with a machine, in few words. `None`: it answers.
pub fn shelf_trouble(view: &LinkView, now: Timestamp) -> Option<String> {
    match machines::look(view) {
        Look::Ready => None,
        Look::Silent => Some(tr("ui.machines.state.silent")),
        Look::ToFix => machines::why_not(view, now),
    }
}

/// The project kept with the words of a new task: the one picked by hand, else the one on screen,
/// which could be another one at the next start. `task_known`: the task it comes from was read, or
/// there is none. `None`: nothing is known yet, it is proposed again.
pub fn spot_to_keep(
    picked: Option<&Spot>,
    on_screen: &Spot,
    shelves: &[Shelf],
    task_known: bool,
) -> Option<Spot> {
    let read = task_known && shelves.iter().any(|s| !s.projects.is_empty());
    picked.or(read.then_some(on_screen)).cloned()
}

/// The project proposed: the one picked by hand, even when it is not there ([`destination`] says
/// it: a note never goes elsewhere without a word), else the main one of the task shown on the side
/// of the points, else the only one there is.
pub fn proposed(picked: Option<&Spot>, shown: Option<Spot>, shelves: &[Shelf]) -> Spot {
    let there = |spot: &Spot| spot.project.is_none() || shelves.iter().any(|s| s.has(spot));
    if let Some(spot) = picked {
        return spot.clone();
    }
    if let Some(spot) = shown {
        // A task in no project says "no project".
        let none = spot
            .project
            .as_ref()
            .is_none_or(|p| p.as_str() == NO_PROJECT);
        if none {
            return Spot::default();
        }
        if there(&spot) {
            return spot;
        }
    }
    let mut all = shelves
        .iter()
        .flat_map(|s| s.projects.iter().map(move |(id, _)| (s, id)));
    match (all.next(), all.next()) {
        (Some((shelf, id)), None) => Spot {
            machine: shelf.machine.clone(),
            project: Some(id.clone()),
        },
        _ => Spot::default(),
    }
}

/// What the field of the project shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Destination {
    /// "Inwink Front", or "No project".
    pub name: String,
    /// The other machine it is on.
    pub machine: Option<String>,
    pub project: bool,
    /// The project chosen is not there: another one is to be chosen.
    pub gone: bool,
    /// There is a list to open.
    pub pickable: bool,
    /// "Office PC · Not answering", or the project is gone: nothing can be made there now.
    pub trouble: Option<String>,
}

pub fn destination(spot: &Spot, shelves: &[Shelf]) -> Destination {
    let shelf = shelves.iter().find(|s| s.machine == spot.machine);
    let found = spot.project.as_ref().and_then(|id| {
        let projects = shelf.into_iter().flat_map(|s| &s.projects);
        projects
            .filter(|(p, _)| p == id)
            .map(|(_, name)| name)
            .next()
    });
    let away = shelf.filter(|s| s.machine.is_some());
    let gone = spot.project.is_some() && found.is_none();
    let silent = away.and_then(|s| {
        let why = s.trouble.as_ref()?;
        Some(format!("{} · {why}", s.name))
    });
    Destination {
        name: found.cloned().unwrap_or_else(|| {
            tr(match gone {
                true => "ui.quick_note.project.gone",
                false => "ui.quick_note.no_project",
            })
        }),
        machine: away.map(|s| s.name.clone()),
        project: found.is_some(),
        gone,
        pickable: gone || shelves.iter().any(|s| !s.projects.is_empty()),
        trouble: silent.or_else(|| gone.then(|| tr("ui.quick_note.project.gone.why"))),
    }
}

/// A line of the list of the projects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectRow {
    Project {
        spot: Spot,
        name: String,
        machine: Option<String>,
    },
    /// A machine that does not answer: nothing to choose there.
    Away(String),
    /// "No project", last.
    NoProject(String),
}

impl ProjectRow {
    /// Where choosing this line puts the task.
    pub fn spot(&self) -> Option<Spot> {
        match self {
            Self::Project { spot, .. } => Some(spot.clone()),
            Self::Away(_) => None,
            Self::NoProject(_) => Some(Spot::default()),
        }
    }
}

/// The projects of every machine that hold each word of `query`, this computer first.
pub fn project_rows(shelves: &[Shelf], query: &str) -> Vec<ProjectRow> {
    let query = query.to_lowercase();
    let holds = |text: String| {
        let text = text.to_lowercase();
        query.split_whitespace().all(|word| text.contains(word))
    };
    let mut rows = Vec::new();
    for shelf in shelves {
        let machine = shelf.machine.is_some().then(|| shelf.name.clone());
        if let Some(why) = &shelf.trouble {
            let line = format!("{} · {why}", shelf.name);
            if holds(line.clone()) {
                rows.push(ProjectRow::Away(line));
            }
            continue;
        }
        for (id, name) in &shelf.projects {
            if holds(format!("{name} {}", shelf.name)) {
                rows.push(ProjectRow::Project {
                    spot: Spot {
                        machine: shelf.machine.clone(),
                        project: Some(id.clone()),
                    },
                    name: name.clone(),
                    machine: machine.clone(),
                });
            }
        }
    }
    let none = tr("ui.quick_note.no_project");
    if holds(none.clone()) {
        rows.push(ProjectRow::NoProject(none));
    }
    rows
}

/// The words of the two choices and of the side of the new task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChoiceWords {
    /// The title of the window.
    pub window: String,
    /// "What the note becomes".
    pub group: String,
    pub point: String,
    pub task: String,
    pub key: String,
    /// "In", in front of the project.
    pub into: String,
    pub change_project: String,
    pub search: String,
    pub placeholder: String,
    pub create: String,
    pub foot: String,
    /// The side of the points, when no task is open.
    pub no_task: String,
    /// Nothing matches the search.
    pub no_match: String,
    /// The words could not be written on the disk.
    pub unsaved: String,
}

pub fn words() -> ChoiceWords {
    ChoiceWords {
        window: tr("ui.quick_note.window"),
        group: tr("ui.quick_note.choice"),
        point: tr("ui.quick_note.choice.point"),
        task: tr("ui.quick_note.choice.task"),
        key: "Ctrl+Tab".to_owned(),
        into: tr("ui.points.note.into"),
        change_project: tr("ui.quick_note.project.change"),
        search: tr("ui.quick_note.project.search"),
        placeholder: tr("ui.quick_note.task.text"),
        create: tr("ui.quick_note.task.create"),
        foot: tr("ui.quick_note.task.foot"),
        no_task: tr("ui.quick_note.no_task"),
        no_match: tr("ui.quick_note.project.none"),
        unsaved: tr("ui.quick_note.unsaved"),
    }
}

/// What is said once the task exists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Created {
    pub line: String,
    /// The name of the task, cut by the screen when it is long.
    pub title: Option<String>,
    /// Files did not go through: the window stays.
    pub missing: bool,
}

pub fn created(to: &Destination, title: &str, missing: bool) -> Created {
    if missing {
        return Created {
            line: trf("ui.quick_note.task.missing", &[("title", title.to_owned())]),
            title: None,
            missing,
        };
    }
    let line = if to.project {
        let project = match &to.machine {
            Some(machine) => format!("{} · {machine}", to.name),
            None => to.name.clone(),
        };
        trf("ui.quick_note.task.done", &[("project", project)])
    } else {
        tr("ui.quick_note.task.done_alone")
    };
    Created {
        line,
        title: Some(title.to_owned()),
        missing,
    }
}
