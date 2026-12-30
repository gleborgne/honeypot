//! The Projects view: the groups, the projects in them, and under each project its tasks by
//! status. Worked out as a flat list of lines, from top to bottom: the screen draws one after
//! the other.

use std::collections::{BTreeMap, BTreeSet};

use honeypot_client::ProjectSummary;
use honeypot_client::board::TaskWorktree;
use honeypot_core::{GroupId, ProjectId, ProjectTree, TaskId};
use honeypot_i18n::{tr, trf, trn};

use crate::board::{Board, Group, Row, Scene, sentence};
use crate::dependents::{Sort, sort_by_held};
use crate::text_search::find;

/// Use the Board's card text and preferred order, without its filters.
pub fn board(scene: &Scene, sort: Sort) -> Board {
    let mut board = scene.board(None);
    if sort == Sort::Unblocks {
        sort_by_held(&mut board.your_turn, scene.tasks);
    }
    for row in &mut board.your_turn {
        row.sentence = sentence(row, scene).whole();
    }
    board
}

/// A line of the tree that folds.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Node {
    Group(GroupId),
    Project(ProjectId),
    /// The tasks linked to nothing.
    Loose,
}

impl Node {
    /// Its name in the preferences, and in the ids of the elements.
    pub fn key(&self) -> String {
        match self {
            Self::Group(id) => format!("group/{id}"),
            Self::Project(id) => format!("project/{id}"),
            Self::Loose => "loose".into(),
        }
    }

    /// The same for its finished tasks, folded apart.
    pub fn done_key(&self) -> String {
        format!("done/{}", self.key())
    }

    /// Open until the human says otherwise? The groups are, so that every project shows.
    fn starts_open(&self) -> bool {
        matches!(self, Self::Group(_))
    }

    fn is_open(&self, open: &BTreeMap<String, bool>) -> bool {
        open.get(&self.key()).copied().unwrap_or(self.starts_open())
    }
}

/// What the human asked to see.
#[derive(Debug, Clone, Copy)]
pub struct Look<'a> {
    pub query: &'a str,
    /// Only what has a task started and not finished.
    pub running_only: bool,
    /// The lines folded or unfolded by the human, by [`Node::key`].
    pub open: &'a BTreeMap<String, bool>,
}

/// How many tasks, each counted once even when several projects share it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub your_turn: usize,
    pub moving: usize,
    pub waiting: usize,
    pub later: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Head {
    pub node: Node,
    pub name: String,
    pub open: bool,
    /// For a group: how many projects it covers.
    pub projects: usize,
    pub counts: Counts,
    /// Those its tasks still hold.
    pub worktrees: usize,
    /// A folded project says what its most pressing task is.
    pub news: Option<News>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct News {
    pub text: String,
    /// Byte range of the task title to emphasize when a decision is needed.
    pub emphasis: Option<std::ops::Range<usize>>,
}

impl Head {
    /// Something is under way in it.
    pub fn live(&self) -> bool {
        self.counts.your_turn + self.counts.moving + self.counts.waiting > 0
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TaskLine<'a> {
    pub row: &'a Row,
    /// Where it stands: the same task may be under several projects.
    pub owner: Node,
    /// First and last of its status under this owner.
    pub first: bool,
    pub last: bool,
    /// The other groups and projects it is linked to.
    pub also: Vec<String>,
}

/// A worktree of the task just above.
#[derive(Debug, Clone, PartialEq)]
pub struct WorktreeLine<'a> {
    pub worktree: &'a TaskWorktree,
    pub task: &'a TaskId,
    pub owner: Node,
    /// Its place among the ones of the task.
    pub place: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Kind<'a> {
    Head(Head),
    Task(TaskLine<'a>),
    Worktree(WorktreeLine<'a>),
    /// "3 finished", which folds.
    Finished {
        owner: Node,
        count: usize,
        open: bool,
    },
    /// An open line with nothing under it.
    Empty(Node),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line<'a> {
    /// How many groups and projects it is under.
    pub depth: usize,
    pub kind: Kind<'a>,
}

/// The branch of the tree before it is flattened into lines.
struct Branch<'a> {
    node: Node,
    name: String,
    /// The tasks linked to it, in the order of the board.
    rows: Vec<&'a Row>,
    children: Vec<Branch<'a>>,
}

const SHOWN: [Group; 5] = [
    Group::YourTurn,
    Group::Moving,
    Group::Waiting,
    Group::Later,
    Group::Snoozed,
];
const FINISHED: [Group; 2] = [Group::Finished, Group::Closed];

fn is_live(row: &Row) -> bool {
    matches!(row.group, Group::YourTurn | Group::Moving | Group::Waiting)
}

fn is_finished(row: &Row) -> bool {
    FINISHED.contains(&row.group)
}

struct Names<'a> {
    tree: &'a ProjectTree,
    projects: &'a [ProjectSummary],
}

impl Names<'_> {
    fn project(&self, id: &ProjectId) -> Option<String> {
        let project = self.projects.iter().find(|p| &p.id == id)?;
        Some(project.label())
    }

    /// The projects of a group that HoneyPot still knows, by name.
    fn projects_of(&self, group: Option<&GroupId>) -> Vec<&ProjectSummary> {
        let mut found: Vec<&ProjectSummary> = self
            .projects
            .iter()
            .filter(|p| self.tree.placed.get(&p.id) == group)
            .collect();
        found.sort_by_cached_key(|p| p.label().to_lowercase());
        found
    }

    /// The other places of a task.
    fn also(&self, row: &Row, owner: &Node) -> Vec<String> {
        let groups = row
            .task
            .groups
            .iter()
            .filter(|g| *owner != Node::Group((*g).clone()))
            .filter_map(|g| self.tree.name(g).map(str::to_owned));
        let projects = row
            .task
            .own_projects
            .iter()
            .filter(|p| *owner != Node::Project((*p).clone()))
            .filter_map(|p| self.project(p));
        groups.chain(projects).collect()
    }
}

fn rows_of(board: &Board, linked: impl Fn(&Row) -> bool) -> Vec<&Row> {
    Group::ALL
        .into_iter()
        .flat_map(|group| board.rows(group))
        .filter(|row| linked(row))
        .collect()
}

fn group_branch<'a>(names: &Names, board: &'a Board, id: &GroupId) -> Branch<'a> {
    Branch {
        node: Node::Group(id.clone()),
        name: names.tree.name(id).unwrap_or_default().to_owned(),
        rows: rows_of(board, |row| row.task.groups.contains(id)),
        children: children(names, board, Some(id)),
    }
}

fn project_branch<'a>(board: &'a Board, project: &ProjectSummary) -> Branch<'a> {
    Branch {
        node: Node::Project(project.id.clone()),
        name: project.label(),
        rows: rows_of(board, |row| row.task.own_projects.contains(&project.id)),
        children: Vec::new(),
    }
}

/// The groups of `parent`, then its projects.
fn children<'a>(names: &Names, board: &'a Board, parent: Option<&GroupId>) -> Vec<Branch<'a>> {
    let groups = names.tree.groups_in(parent).into_iter();
    groups
        .map(|id| group_branch(names, board, id))
        .chain(
            names
                .projects_of(parent)
                .into_iter()
                .map(|p| project_branch(board, p)),
        )
        .collect()
}

impl<'a> Branch<'a> {
    fn every_row(&self) -> BTreeMap<&'a TaskId, &'a Row> {
        let mut rows: BTreeMap<_, _> = self.rows.iter().map(|row| (&row.task.id, *row)).collect();
        for child in &self.children {
            rows.extend(child.every_row());
        }
        rows
    }

    fn counts(&self) -> Counts {
        let mut counts = Counts::default();
        for row in self.every_row().into_values() {
            match row.group {
                Group::YourTurn => counts.your_turn += 1,
                Group::Moving => counts.moving += 1,
                Group::Waiting => counts.waiting += 1,
                Group::Later => counts.later += 1,
                Group::Pinned | Group::Snoozed | Group::Finished | Group::Closed => {}
            }
        }
        counts
    }

    fn worktrees(&self) -> usize {
        let rows = self.every_row().into_values();
        rows.map(|row| row.task.worktrees).sum()
    }

    fn projects(&self) -> usize {
        let own = usize::from(matches!(self.node, Node::Project(_)));
        own + self.children.iter().map(Self::projects).sum::<usize>()
    }

    fn news(&self) -> Option<News> {
        let row = self.rows.iter().find(|row| is_live(row))?;
        let title = &row.task.title;
        if row.group != Group::YourTurn {
            return Some(News {
                text: title.clone(),
                emphasis: None,
            });
        }
        let text = trf(
            "ui.tree.news",
            &[("title", title.clone()), ("say", row.sentence.clone())],
        );
        Some(News {
            emphasis: text.find(title).map(|start| start..start + title.len()),
            text,
        })
    }
}

/// The lines, being written.
struct Writer<'a, 'l> {
    look: Look<'l>,
    names: &'l Names<'l>,
    lines: Vec<Line<'a>>,
}

impl<'a> Writer<'a, '_> {
    fn searching(&self) -> bool {
        !self.look.query.trim().is_empty()
    }

    fn named(&self, branch: &Branch) -> bool {
        find(&branch.name, self.look.query).is_some()
    }

    /// `within`: the name of a line above is what the human looks for, so all of it shows.
    fn keeps(&self, row: &Row, within: bool) -> bool {
        (!self.look.running_only || is_live(row))
            && (within || !self.searching() || find(&row.task.title, self.look.query).is_some())
    }

    fn shows(&self, branch: &Branch, within: bool) -> bool {
        let within = within || self.named(branch);
        (!self.look.running_only && (within || !self.searching()))
            || branch.rows.iter().any(|row| self.keeps(row, within))
            || branch.children.iter().any(|b| self.shows(b, within))
    }

    /// Something found is under this line, not only its own name.
    fn found_under(&self, branch: &Branch) -> bool {
        self.searching()
            && (branch.rows.iter().any(|row| self.keeps(row, false))
                || branch
                    .children
                    .iter()
                    .any(|b| self.named(b) && self.shows(b, false) || self.found_under(b)))
    }

    fn push(&mut self, depth: usize, kind: Kind<'a>) {
        self.lines.push(Line { depth, kind });
    }

    fn write(&mut self, branch: &Branch<'a>, depth: usize, within: bool) {
        if !self.shows(branch, within) {
            return;
        }
        let within = within || self.named(branch);
        let found = self.found_under(branch);
        let open = found || branch.node.is_open(self.look.open);
        let is_project = matches!(branch.node, Node::Project(_));
        self.push(
            depth,
            Kind::Head(Head {
                node: branch.node.clone(),
                name: branch.name.clone(),
                open,
                projects: branch.projects(),
                counts: branch.counts(),
                worktrees: branch.worktrees(),
                news: (is_project && !open).then(|| branch.news()).flatten(),
            }),
        );
        if !open {
            return;
        }
        let before = self.lines.len();
        self.tasks(branch, depth + 1, within);
        for child in &branch.children {
            self.write(child, depth + 1, within);
        }
        if self.lines.len() == before {
            self.push(depth + 1, Kind::Empty(branch.node.clone()));
        }
    }

    fn tasks(&mut self, branch: &Branch<'a>, depth: usize, within: bool) {
        let kept: Vec<&'a Row> = branch
            .rows
            .iter()
            .copied()
            .filter(|row| self.keeps(row, within))
            .collect();
        for group in SHOWN {
            let rows: Vec<&'a Row> = kept.iter().copied().filter(|r| r.group == group).collect();
            self.status(branch, depth, &rows);
        }
        let finished: Vec<&'a Row> = kept.into_iter().filter(|row| is_finished(row)).collect();
        if finished.is_empty() {
            return;
        }
        let found = self.searching() && finished.iter().any(|row| self.keeps(row, false));
        let known = self.look.open.get(&branch.node.done_key()).copied();
        let open = found || known.unwrap_or(false);
        let owner = branch.node.clone();
        let count = finished.len();
        self.push(depth, Kind::Finished { owner, count, open });
        if open {
            self.status(branch, depth, &finished);
        }
    }

    fn status(&mut self, branch: &Branch<'a>, depth: usize, rows: &[&'a Row]) {
        for (ix, row) in rows.iter().enumerate() {
            let line = TaskLine {
                row,
                owner: branch.node.clone(),
                first: ix == 0,
                last: ix + 1 == rows.len(),
                also: self.names.also(row, &branch.node),
            };
            self.push(depth, Kind::Task(line));
            for (place, worktree) in row.task.worktree_list.iter().enumerate() {
                let line = WorktreeLine {
                    worktree,
                    task: &row.task.id,
                    owner: branch.node.clone(),
                    place,
                };
                self.push(depth, Kind::Worktree(line));
            }
        }
    }
}

/// Every line on screen. `board` holds all the tasks, without a filter.
pub fn lines<'a>(
    tree: &ProjectTree,
    projects: &[ProjectSummary],
    board: &'a Board,
    look: Look,
) -> Vec<Line<'a>> {
    let names = Names { tree, projects };
    let mut writer = Writer {
        look,
        names: &names,
        lines: Vec::new(),
    };
    for branch in children(&names, board, None) {
        writer.write(&branch, 0, false);
    }
    // A project taken out of HoneyPot leaves its tasks without a place.
    let known: BTreeSet<&ProjectId> = projects.iter().map(|p| &p.id).collect();
    let loose = Branch {
        node: Node::Loose,
        name: tr("ui.tree.loose"),
        rows: rows_of(board, |row| {
            !row.task.own_projects.iter().any(|p| known.contains(p))
                && !row.task.groups.iter().any(|g| tree.groups.contains_key(g))
        }),
        children: Vec::new(),
    };
    if !loose.rows.is_empty() {
        writer.write(&loose, 0, false);
    }
    writer.lines
}

/// Every group and project, to fold or unfold them all.
pub fn nodes(tree: &ProjectTree, projects: &[ProjectSummary]) -> Vec<Node> {
    let groups = tree.groups.keys().cloned().map(Node::Group);
    let projects = projects.iter().map(|p| Node::Project(p.id.clone()));
    groups.chain(projects).collect()
}

/// Is a line of the tree open?
pub fn any_open(nodes: &[Node], open: &BTreeMap<String, bool>) -> bool {
    nodes.iter().any(|node| node.is_open(open))
}

/// Count projects once even when several tasks need attention there.
pub fn title(projects: &[ProjectSummary], board: &Board) -> (String, String) {
    let total = projects.len();
    let all = trn("ui.tree.projects", total);
    if board.your_turn.is_empty() {
        return (all, tr("ui.tree.title.quiet"));
    }
    let yours = trn("ui.tree.title.yours", board.your_turn.len());
    let known: BTreeSet<_> = projects.iter().map(|p| &p.id).collect();
    let mut affected = BTreeSet::new();
    for row in &board.your_turn {
        let mut linked = false;
        for id in &row.task.own_projects {
            if known.contains(id) {
                linked = true;
                affected.insert(id);
            }
        }
        // A task can belong only to a group or to no project at all.
        if !linked {
            return (yours, all);
        }
    }
    let detail = trf(
        "ui.tree.title.in",
        &[
            ("projects", trn("ui.tree.projects", affected.len())),
            ("total", total.to_string()),
        ],
    );
    (yours, detail)
}

#[cfg(test)]
mod tests;
