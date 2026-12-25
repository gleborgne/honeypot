//! Choosing groups and projects: the lines of the menu that links them to a task, and the
//! places a group or a project can move to.

use std::collections::HashSet;

use honeypot_client::{Links, ProjectSummary};
use honeypot_core::{GroupId, ProjectId, ProjectTree};

use crate::project_tree::Node;
use crate::text_search::find;

/// Is a line of the menu chosen?
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    No,
    Yes,
    /// A chosen group already covers it.
    Covered,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickLine {
    pub depth: usize,
    pub node: Node,
    pub name: String,
    /// For a group: how many projects it covers.
    pub projects: usize,
    pub pick: Pick,
    /// A group that can be folded, and whether it is. `None`: nothing to fold, or a search,
    /// which shows all it finds.
    pub folded: Option<bool>,
}

/// The groups whose content a menu shows.
#[derive(Debug, Clone, Copy)]
pub enum Unfolded<'a> {
    All,
    Only(&'a HashSet<GroupId>),
}

/// The groups and the projects that match `query`, with the groups they are in. Without a query,
/// only what the `unfolded` groups hold.
pub fn lines(
    tree: &ProjectTree,
    projects: &[ProjectSummary],
    links: &Links,
    query: &str,
    unfolded: Unfolded<'_>,
) -> Vec<PickLine> {
    let mut found = Vec::new();
    let menu = Menu {
        tree,
        projects,
        links,
        query,
        unfolded,
    };
    menu.write(None, 0, false, false, &mut found);
    found
}

struct Menu<'a> {
    tree: &'a ProjectTree,
    projects: &'a [ProjectSummary],
    links: &'a Links,
    query: &'a str,
    unfolded: Unfolded<'a>,
}

impl Menu<'_> {
    fn matches(&self, name: &str) -> bool {
        self.query.trim().is_empty() || find(name, self.query).is_some()
    }

    /// `None`: this menu does not fold now.
    fn folds(&self, group: &GroupId) -> Option<bool> {
        match self.unfolded {
            Unfolded::Only(open) if self.query.trim().is_empty() => Some(!open.contains(group)),
            _ => None,
        }
    }

    fn known(&self, group: &GroupId) -> usize {
        let scope = self.tree.scope(group);
        self.projects
            .iter()
            .filter(|p| scope.contains(&p.id))
            .count()
    }

    fn write(
        &self,
        parent: Option<&GroupId>,
        depth: usize,
        within: bool,
        covered: bool,
        out: &mut Vec<PickLine>,
    ) {
        let pick = |chosen: bool| match (covered, chosen) {
            (true, _) => Pick::Covered,
            (false, true) => Pick::Yes,
            (false, false) => Pick::No,
        };
        for id in self.tree.groups_in(parent) {
            let name = self.tree.name(id).unwrap_or_default().to_owned();
            let chosen = self.links.groups.contains(id);
            let named = within || self.matches(&name);
            let mut line = PickLine {
                depth,
                node: Node::Group(id.clone()),
                name,
                projects: self.known(id),
                pick: pick(chosen),
                folded: None,
            };
            let at = out.len();
            self.write(Some(id), depth + 1, named, covered || chosen, out);
            if out.len() > at {
                line.folded = self.folds(id);
                if line.folded == Some(true) {
                    out.truncate(at);
                }
            }
            if named || out.len() > at {
                out.insert(at, line);
            }
        }
        let mut here: Vec<&ProjectSummary> = self
            .projects
            .iter()
            .filter(|p| self.tree.placed.get(&p.id) == parent)
            .collect();
        here.sort_by_cached_key(|p| p.label().to_lowercase());
        for project in here {
            let name = project.label();
            if within || self.matches(&name) {
                out.push(PickLine {
                    depth,
                    node: Node::Project(project.id.clone()),
                    name,
                    projects: 1,
                    pick: pick(self.links.projects.contains(&project.id)),
                    folded: None,
                });
            }
        }
    }
}

/// Links `node`, or takes it out. A group replaces what it covers: those projects are linked
/// through it from now on.
pub fn toggle(tree: &ProjectTree, links: &Links, node: &Node) -> Links {
    let mut links = links.clone();
    match node {
        Node::Project(id) if links.projects.contains(id) => links.projects.retain(|p| p != id),
        Node::Project(id) => links.projects.push(id.clone()),
        Node::Group(id) if links.groups.contains(id) => links.groups.retain(|g| g != id),
        Node::Group(id) => {
            let scope = tree.scope(id);
            links.projects.retain(|p| !scope.contains(p));
            links.groups.retain(|g| !tree.is_within(g, id));
            links.groups.push(id.clone());
        }
        Node::Loose => {}
    }
    links
}

/// What the tasks of a project, or of a group and all it holds, are linked to.
pub fn covered_by(tree: &ProjectTree, node: &Node) -> Links {
    match node {
        Node::Project(id) => Links::from(vec![id.clone()]),
        Node::Group(id) => Links {
            projects: tree.scope(id),
            groups: tree
                .groups
                .keys()
                .filter(|g| tree.is_within(g, id))
                .cloned()
                .collect(),
        },
        Node::Loose => Links::default(),
    }
}

/// A place in the menu "Move to…".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Destination {
    pub depth: usize,
    /// `None`: out of the groups.
    pub group: Option<GroupId>,
    pub name: String,
    /// It is there now.
    pub here: bool,
}

/// The group a group or a project sits in.
pub fn place_of(tree: &ProjectTree, node: &Node) -> Option<GroupId> {
    match node {
        Node::Group(id) => tree.parent(id).cloned(),
        Node::Project(id) => tree.placed.get(id).cloned(),
        Node::Loose => None,
    }
}

/// Can `node` go in `group`? Not a group in itself, nor in a group it holds.
pub fn can_move(tree: &ProjectTree, node: &Node, group: Option<&GroupId>) -> bool {
    match (node, group) {
        (Node::Loose, _) => false,
        (Node::Group(id), Some(group)) => !tree.is_within(group, id),
        _ => true,
    }
}

/// The groups `node` can go in, after "out of the groups" (named `outside`).
pub fn destinations(tree: &ProjectTree, node: &Node, outside: String) -> Vec<Destination> {
    fn write(
        tree: &ProjectTree,
        node: &Node,
        at: Option<&GroupId>,
        depth: usize,
        out: &mut Vec<Destination>,
    ) {
        for id in tree.groups_in(at) {
            if can_move(tree, node, Some(id)) {
                out.push(Destination {
                    depth,
                    group: Some(id.clone()),
                    name: tree.name(id).unwrap_or_default().to_owned(),
                    here: place_of(tree, node).as_ref() == Some(id),
                });
                write(tree, node, Some(id), depth + 1, out);
            }
        }
    }
    let mut out = vec![Destination {
        depth: 0,
        group: None,
        name: outside,
        here: place_of(tree, node).is_none(),
    }];
    write(tree, node, None, 0, &mut out);
    out
}

/// The groups `project` is in, from the top: "inwink / Sites".
pub fn path_text(tree: &ProjectTree, project: &ProjectId) -> String {
    let Some(group) = tree.placed.get(project) else {
        return String::new();
    };
    let names: Vec<&str> = tree
        .path(group)
        .into_iter()
        .filter_map(|g| tree.name(g))
        .collect();
    names.join(" / ")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `work` holds `api` and the group `shop`, which holds `web`; `solo` is alone.
    fn tree() -> ProjectTree {
        let mut tree = ProjectTree::default();
        tree.create(&"work".into(), "Work", None, &[], &["api".into()]);
        let work: GroupId = "work".into();
        tree.create(&"shop".into(), "Shop", Some(&work), &[], &["web".into()]);
        tree
    }

    fn projects() -> Vec<ProjectSummary> {
        ["api", "solo", "web"]
            .map(|id| ProjectSummary {
                id: id.into(),
                name: String::new(),
                repos: vec![],
                folders: vec![],
                active_tasks: 0,
            })
            .to_vec()
    }

    fn names(links: &Links, query: &str) -> Vec<(usize, String, Pick)> {
        lines(&tree(), &projects(), links, query, Unfolded::All)
            .into_iter()
            .map(|l| (l.depth, l.name, l.pick))
            .collect()
    }

    #[test]
    fn the_menu_is_the_tree_and_a_search_keeps_the_groups_above() {
        let line = |depth, name: &str, pick| (depth, name.to_owned(), pick);
        assert_eq!(
            names(&Links::default(), ""),
            [
                line(0, "Work", Pick::No),
                line(1, "Shop", Pick::No),
                line(2, "web", Pick::No),
                line(1, "api", Pick::No),
                line(0, "solo", Pick::No),
            ]
        );
        assert_eq!(
            names(&Links::default(), "WEB"),
            [
                line(0, "Work", Pick::No),
                line(1, "Shop", Pick::No),
                line(2, "web", Pick::No),
            ]
        );
        assert_eq!(names(&Links::default(), "zzz"), []);
    }

    #[test]
    fn groups_stay_folded_until_opened_or_searched() {
        let shown = |open: &[&str], query: &str| -> Vec<(String, Option<bool>)> {
            let open: HashSet<GroupId> = open.iter().map(|id| GroupId::from(*id)).collect();
            let open = Unfolded::Only(&open);
            lines(&tree(), &projects(), &Links::default(), query, open)
                .into_iter()
                .map(|l| (l.name, l.folded))
                .collect()
        };
        let line = |name: &str, folded| (name.to_owned(), folded);
        assert_eq!(
            shown(&[], ""),
            [line("Work", Some(true)), line("solo", None)]
        );
        assert_eq!(
            shown(&["work"], ""),
            [
                line("Work", Some(false)),
                line("Shop", Some(true)),
                line("api", None),
                line("solo", None),
            ]
        );
        assert_eq!(
            shown(&[], "web"),
            [line("Work", None), line("Shop", None), line("web", None)]
        );
    }

    #[test]
    fn a_group_takes_the_place_of_what_it_covers() {
        let tree = tree();
        let links = Links {
            projects: vec!["solo".into(), "web".into()],
            groups: vec!["shop".into()],
        };
        let links = toggle(&tree, &links, &Node::Group("work".into()));
        assert_eq!(links.projects, [ProjectId::from("solo")]);
        assert_eq!(links.groups, [GroupId::from("work")]);
        let picks: Vec<Pick> = names(&links, "").into_iter().map(|l| l.2).collect();
        assert_eq!(
            picks,
            [
                Pick::Yes,
                Pick::Covered,
                Pick::Covered,
                Pick::Covered,
                Pick::Yes
            ]
        );
        let links = toggle(&tree, &links, &Node::Group("work".into()));
        assert_eq!(links, Links::from(vec!["solo".into()]));
        let links = toggle(&tree, &links, &Node::Project("solo".into()));
        assert!(links.is_empty());
    }

    #[test]
    fn a_group_can_go_anywhere_but_in_itself() {
        let tree = tree();
        let to = |node: Node| -> Vec<(String, bool)> {
            destinations(&tree, &node, "out".into())
                .into_iter()
                .map(|d| (d.name, d.here))
                .collect()
        };
        assert_eq!(to(Node::Group("work".into())), [("out".into(), true)]);
        assert_eq!(
            to(Node::Project("web".into())),
            [
                ("out".into(), false),
                ("Work".into(), false),
                ("Shop".into(), true)
            ]
        );
        assert_eq!(path_text(&tree, &"web".into()), "Work / Shop");
        assert_eq!(path_text(&tree, &"solo".into()), "");
    }
}
