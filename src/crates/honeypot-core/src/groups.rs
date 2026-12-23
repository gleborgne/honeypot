//! The groups the human arranges the projects in (§8): groups inside groups, projects as leaves.
//!
//! A project sits in one group at most; one that sits nowhere is at the top of the tree. The
//! tree is part of the global journal: see [`crate::GlobalState`].

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::{GroupId, ProjectId, TaskId};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectGroup {
    pub name: String,
    /// The group it sits in; `None` at the top of the tree.
    #[serde(default)]
    pub parent: Option<GroupId>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectTree {
    pub groups: BTreeMap<GroupId, ProjectGroup>,
    /// The group of each project; a project at the top is not in it.
    pub placed: BTreeMap<ProjectId, GroupId>,
}

/// What undoing a group changed: enough to put everything back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemovedGroup {
    pub group: GroupId,
    pub name: String,
    pub parent: Option<GroupId>,
    /// What it held, directly.
    pub groups: Vec<GroupId>,
    pub projects: Vec<ProjectId>,
    /// The links of the tasks that were linked to it, as they were.
    pub tasks: Vec<TaskLinks>,
}

/// What a task is linked to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskLinks {
    pub task: TaskId,
    pub projects: Vec<ProjectId>,
    pub groups: Vec<GroupId>,
}

impl ProjectTree {
    pub fn name(&self, group: &GroupId) -> Option<&str> {
        self.groups.get(group).map(|g| g.name.as_str())
    }

    pub fn parent(&self, group: &GroupId) -> Option<&GroupId> {
        self.groups.get(group)?.parent.as_ref()
    }

    /// The groups directly in `parent` (`None`: at the top), by name.
    pub fn groups_in(&self, parent: Option<&GroupId>) -> Vec<&GroupId> {
        let mut found: Vec<_> = self
            .groups
            .iter()
            .filter(|(_, g)| g.parent.as_ref() == parent)
            .map(|(id, g)| (g.name.to_lowercase(), id))
            .collect();
        found.sort();
        found.into_iter().map(|(_, id)| id).collect()
    }

    /// The projects directly in `group`, by id.
    pub fn projects_in<'a>(&'a self, group: &'a GroupId) -> impl Iterator<Item = &'a ProjectId> {
        self.placed
            .iter()
            .filter(move |(_, g)| *g == group)
            .map(|(project, _)| project)
    }

    /// Every project a group covers: its own first, then those of the groups inside it.
    pub fn scope(&self, group: &GroupId) -> Vec<ProjectId> {
        let mut projects: Vec<ProjectId> = self.projects_in(group).cloned().collect();
        for inner in self.groups_in(Some(group)) {
            projects.extend(self.scope(inner));
        }
        projects
    }

    /// From the top of the tree down to `group`, itself included.
    pub fn path(&self, group: &GroupId) -> Vec<&GroupId> {
        let mut path = Vec::new();
        let mut current = self.groups.get_key_value(group);
        while let Some((id, record)) = current {
            path.push(id);
            current = record
                .parent
                .as_ref()
                .and_then(|p| self.groups.get_key_value(p));
        }
        path.reverse();
        path
    }

    /// Is `group` the group `above`, or somewhere inside it?
    pub fn is_within(&self, group: &GroupId, above: &GroupId) -> bool {
        self.path(group).contains(&above)
    }

    /// What undoing `group` would move up, without the links of the tasks.
    pub fn removal(&self, group: &GroupId) -> Option<RemovedGroup> {
        let record = self.groups.get(group)?;
        Some(RemovedGroup {
            group: group.clone(),
            name: record.name.clone(),
            parent: record.parent.clone(),
            groups: self.groups_in(Some(group)).into_iter().cloned().collect(),
            projects: self.projects_in(group).cloned().collect(),
            tasks: Vec::new(),
        })
    }

    /// The part of `removed` that is still where its removal left it: the human may have
    /// moved the rest since.
    pub fn still_there(&self, removed: &RemovedGroup) -> RemovedGroup {
        let parent = removed
            .parent
            .clone()
            .filter(|p| self.groups.contains_key(p));
        let here = parent.as_ref();
        RemovedGroup {
            groups: removed
                .groups
                .iter()
                .filter(|g| self.groups.contains_key(g) && self.parent(g) == here)
                .cloned()
                .collect(),
            projects: removed
                .projects
                .iter()
                .filter(|p| self.placed.get(p) == here)
                .cloned()
                .collect(),
            parent,
            ..removed.clone()
        }
    }

    // -- changes. A change that makes no sense is ignored, like every event about something
    //    unknown: the journal is the source of truth. ----------------------------------------

    /// Adds a group, and moves `groups` and `projects` into it.
    pub fn create(
        &mut self,
        group: &GroupId,
        name: &str,
        parent: Option<&GroupId>,
        groups: &[GroupId],
        projects: &[ProjectId],
    ) {
        if self.groups.contains_key(group) {
            return;
        }
        let record = ProjectGroup {
            name: name.to_owned(),
            parent: parent.filter(|p| self.groups.contains_key(p)).cloned(),
        };
        self.groups.insert(group.clone(), record);
        for inner in groups {
            self.move_group(inner, Some(group));
        }
        for project in projects {
            self.place(project, Some(group));
        }
    }

    pub fn rename(&mut self, group: &GroupId, name: &str) {
        if let Some(record) = self.groups.get_mut(group) {
            name.clone_into(&mut record.name);
        }
    }

    /// A group never goes inside itself.
    pub fn move_group(&mut self, group: &GroupId, parent: Option<&GroupId>) {
        if parent.is_some_and(|p| !self.groups.contains_key(p) || self.is_within(p, group)) {
            return;
        }
        if let Some(record) = self.groups.get_mut(group) {
            record.parent = parent.cloned();
        }
    }

    /// Undoes a group: what it held goes up one level.
    pub fn remove(&mut self, group: &GroupId) {
        let Some(removed) = self.removal(group) else {
            return;
        };
        for inner in &removed.groups {
            self.move_group(inner, removed.parent.as_ref());
        }
        for project in &removed.projects {
            self.place(project, removed.parent.as_ref());
        }
        self.groups.remove(group);
    }

    /// Puts a project in a group, or at the top.
    pub fn place(&mut self, project: &ProjectId, group: Option<&GroupId>) {
        match group {
            Some(group) if self.groups.contains_key(group) => {
                self.placed.insert(project.clone(), group.clone());
            }
            Some(_) => {}
            None => {
                self.placed.remove(project);
            }
        }
    }
}

/// `linked`, then the projects of `groups`, each once: the scope of a task.
pub fn task_scope(tree: &ProjectTree, linked: &[ProjectId], groups: &[GroupId]) -> Vec<ProjectId> {
    let mut seen = BTreeSet::new();
    linked
        .iter()
        .cloned()
        .chain(groups.iter().flat_map(|g| tree.scope(g)))
        .filter(|p| seen.insert(p.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `work` holds `api` and the group `shop`, which holds `web` and `cart`.
    fn tree() -> ProjectTree {
        let mut tree = ProjectTree::default();
        tree.create(&"work".into(), "Work", None, &[], &["api".into()]);
        tree.create(
            &"shop".into(),
            "Shop",
            Some(&"work".into()),
            &[],
            &["web".into(), "cart".into()],
        );
        tree
    }

    fn ids(projects: &[&str]) -> Vec<ProjectId> {
        projects.iter().map(|p| ProjectId::from(*p)).collect()
    }

    #[test]
    fn a_group_covers_the_projects_of_the_groups_inside_it() {
        let tree = tree();
        assert_eq!(tree.scope(&"work".into()), ids(&["api", "cart", "web"]));
        assert_eq!(tree.scope(&"nope".into()), ids(&[]));
        assert_eq!(tree.path(&"shop".into()), [&"work".into(), &"shop".into()]);
        let scope = task_scope(&tree, &ids(&["web"]), &["work".into(), "shop".into()]);
        assert_eq!(scope, ids(&["web", "api", "cart"]));
    }

    #[test]
    fn a_group_never_goes_inside_itself() {
        let mut tree = tree();
        let before = tree.clone();
        tree.move_group(&"work".into(), Some(&"shop".into()));
        tree.move_group(&"work".into(), Some(&"work".into()));
        tree.move_group(&"work".into(), Some(&"nope".into()));
        tree.place(&"api".into(), Some(&"nope".into()));
        assert_eq!(tree, before);
        tree.move_group(&"shop".into(), None);
        assert_eq!(tree.groups_in(None), [&"shop".into(), &"work".into()]);
    }

    #[test]
    fn undoing_a_group_moves_what_it_held_up_and_can_be_taken_back() {
        let mut tree = tree();
        let before = tree.clone();
        let removed = tree.removal(&"shop".into()).unwrap();
        tree.remove(&"shop".into());
        assert_eq!(tree.scope(&"work".into()), ids(&["api", "cart", "web"]));
        assert_eq!(tree.groups.len(), 1);

        let mut back = tree.clone();
        let r = back.still_there(&removed);
        back.create(&r.group, &r.name, r.parent.as_ref(), &r.groups, &r.projects);
        assert_eq!(back, before);

        // What moved since stays where it is.
        tree.place(&"web".into(), None);
        assert_eq!(tree.still_there(&removed).projects, ids(&["cart"]));
        tree.remove(&"work".into());
        assert_eq!(tree, ProjectTree::default());
        assert_eq!(tree.still_there(&removed).parent, None);
    }
}
