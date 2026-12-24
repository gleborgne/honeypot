//! What the search of the whole app (`Ctrl+K`) finds, and in which order: tasks, projects,
//! groups, agents and documents, each with its kind and with where it belongs.

use std::cmp::Reverse;

use honeypot_client::board::BoardTask;
use honeypot_client::{AgentDetail, ProjectSummary};
use honeypot_core::{GroupId, ProjectId, ProjectTree, TaskId};
use honeypot_i18n::tr;
use jiff::Timestamp;

use crate::board::linked_text;
use crate::namesakes::full_names;
use crate::style::AppIcon;
use crate::task_filter::{is_in_ticket, ticket_name, words};
use crate::text_search::find;

/// Results on screen at most: past that, one more letter helps more than scrolling.
pub const SHOWN: usize = 50;

/// What a result opens.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Target {
    Task(TaskId),
    Project(ProjectId),
    Group(GroupId),
    /// `project`: the agent is in the folder of that project; `None`: in the root folder.
    Agent {
        name: String,
        project: Option<ProjectId>,
    },
    Document {
        task: TaskId,
        name: String,
    },
}

/// The kinds, in the order that settles a tie.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Task,
    Project,
    Group,
    Agent,
    Document,
}

impl Kind {
    pub fn label(self) -> String {
        tr(match self {
            Self::Task => "ui.palette.kind.task",
            Self::Project => "ui.palette.kind.project",
            Self::Group => "ui.palette.kind.group",
            Self::Agent => "ui.palette.kind.agent",
            Self::Document => "ui.palette.kind.document",
        })
    }

    pub fn icon(self) -> AppIcon {
        match self {
            Self::Task => AppIcon::NavThread,
            Self::Project => AppIcon::Project,
            Self::Group => AppIcon::Folder,
            Self::Agent => AppIcon::Agent,
            Self::Document => AppIcon::FileRead,
        }
    }
}

/// One thing the search can find.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub target: Target,
    pub kind: Kind,
    pub name: String,
    /// Where it belongs: the project of a task, the task of a document…
    pub scope: String,
    /// A closed task, or a document of one: still found, after the others.
    pub closed: bool,
    ticket: Option<String>,
    /// Other names it is found by: branches, the file name of a document.
    also: Vec<String>,
    changed: Option<Timestamp>,
}

/// A result, with why it is there when its name does not say it.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub entry: Entry,
    /// The ticket or the branch that matched.
    pub matched: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Results {
    pub found: Vec<Found>,
    /// Results past [`SHOWN`].
    pub more: usize,
}

/// The names of the groups down to this one: "Clients / Shop".
fn path(tree: &ProjectTree, group: Option<&GroupId>) -> String {
    let mut names = Vec::new();
    let mut at = group;
    // A tree has no loop, but a broken file could: stop after its size.
    while let Some(id) = at.filter(|_| names.len() < tree.groups.len()) {
        names.push(tree.name(id).unwrap_or_default());
        at = tree.parent(id);
    }
    names.reverse();
    names.join(" / ")
}

/// Everything there is to find. `agents`: those of the root folder, then of each project.
pub fn entries(
    tasks: &[BoardTask],
    projects: &[ProjectSummary],
    tree: &ProjectTree,
    agents: &[(Option<ProjectId>, AgentDetail)],
) -> Vec<Entry> {
    let mut all = Vec::new();
    let plain = |target, kind, name, scope| Entry {
        target,
        kind,
        name,
        scope,
        closed: false,
        ticket: None,
        also: Vec::new(),
        changed: None,
    };
    for task in tasks {
        let closed = task.closed_at.is_some();
        let changed = Some(task.updated_at);
        for document in &task.document_names {
            let target = Target::Document {
                task: task.id.clone(),
                name: document.name.clone(),
            };
            let title = Some(document.title.clone()).filter(|t| !t.trim().is_empty());
            let name = title.unwrap_or_else(|| document.name.clone());
            all.push(Entry {
                closed,
                changed,
                also: vec![document.name.clone()],
                ..plain(target, Kind::Document, name, task.title.clone())
            });
        }
        let target = Target::Task(task.id.clone());
        all.push(Entry {
            closed,
            changed,
            ticket: task.ticket_url.clone(),
            also: task.branches.clone(),
            ..plain(target, Kind::Task, task.title.clone(), linked_text(task))
        });
    }
    for project in projects {
        let target = Target::Project(project.id.clone());
        let scope = path(tree, tree.placed.get(&project.id));
        all.push(Entry {
            also: vec![project.id.to_string()],
            ..plain(target, Kind::Project, project.label(), scope)
        });
    }
    for (id, group) in &tree.groups {
        let target = Target::Group(id.clone());
        let scope = path(tree, group.parent.as_ref());
        all.push(plain(target, Kind::Group, group.name.clone(), scope));
    }
    let names = full_names(projects, tree);
    for (project, agent) in agents {
        let scope = match project {
            Some(id) => names.get(id).cloned().unwrap_or_else(|| id.to_string()),
            None => tr("ui.palette.every_project"),
        };
        let target = Target::Agent {
            name: agent.name.clone(),
            project: project.clone(),
        };
        all.push(plain(target, Kind::Agent, agent.name.clone(), scope));
    }
    all
}

/// How well a name answers a word: the lower the better. `None`: it is not in it.
fn place(name: &str, word: &str) -> Option<u32> {
    let at = find(name, word)?;
    let inside_a_word = name[..at.start]
        .chars()
        .next_back()
        .is_some_and(char::is_alphanumeric);
    Some(match (at.start == 0, at.end == name.len()) {
        (true, true) => 0,
        (true, false) => 1,
        _ if !inside_a_word => 2,
        _ => 4,
    })
}

/// How well something answers the whole query; each word must be somewhere. `scope` helps
/// ("dev honeypot"), but never answers alone: a project would bring all its tasks.
pub(crate) fn rank(
    query: &str,
    name: &str,
    scope: &str,
    other: impl Fn(&str) -> Option<u32>,
) -> Option<u32> {
    let mut named = false;
    let mut total = 0;
    for word in words(query) {
        let own = [place(name, word), other(word)].into_iter().flatten().min();
        named |= own.is_some();
        total += own.or_else(|| find(scope, word).map(|_| 8))?;
    }
    // The words as they were typed, together, beat the same words here and there.
    let phrase = place(name, query).map_or(3, |place| place.min(2));
    named.then_some(total * 4 + phrase)
}

impl Entry {
    /// How well its ticket or a branch answers a word, and which one.
    fn other(&self, word: &str) -> Option<(u32, String)> {
        let ticket = self.ticket.as_deref().and_then(|ticket| {
            let name = ticket_name(ticket)?;
            let near = place(name.trim_start_matches('#'), word);
            let near = near.or_else(|| is_in_ticket(ticket, word).then_some(0))?;
            Some((near, name))
        });
        // After the same thing in a title.
        let also = self
            .also
            .iter()
            .filter_map(|name| Some((place(name, word)? + 3, name.clone())));
        ticket.into_iter().chain(also).min_by_key(|(at, _)| *at)
    }

    fn rank(&self, query: &str) -> Option<u32> {
        rank(query, &self.name, &self.scope, |word| {
            self.other(word).map(|(at, _)| at)
        })
    }

    fn found(self, query: &str) -> Found {
        let matched = words(query)
            .filter(|word| find(&self.name, word).is_none())
            .find_map(|word| self.other(word))
            .map(|(_, name)| name);
        Found {
            entry: self,
            matched,
        }
    }
}

/// The best results first. Without a word: the open tasks, the last changed first.
pub fn search(entries: Vec<Entry>, query: &str) -> Results {
    let nothing_typed = words(query).next().is_none();
    let mut ranked: Vec<(u32, Entry)> = entries
        .into_iter()
        .filter_map(|entry| {
            if nothing_typed {
                return (entry.kind == Kind::Task && !entry.closed).then_some((0, entry));
            }
            Some((entry.rank(query)?, entry))
        })
        .collect();
    ranked.sort_by(|(a, x), (b, y)| {
        let (left, right) = (Reverse(x.changed), Reverse(y.changed));
        (a, x.closed, x.kind, left, &x.name).cmp(&(b, y.closed, y.kind, right, &y.name))
    });
    Results {
        more: ranked.len().saturating_sub(SHOWN),
        found: ranked
            .into_iter()
            .take(SHOWN)
            .map(|(_, entry)| entry.found(query))
            .collect(),
    }
}

#[cfg(test)]
mod tests;
