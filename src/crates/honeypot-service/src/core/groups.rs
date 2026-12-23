//! The groups of projects: checked, then written in the global journal.

use super::{Core, lock};
use crate::error::{ApiError, ApiResult};
use honeypot_core::{
    GlobalEvent, GroupId, ProjectId, ProjectTree, RemovedGroup, TaskEvent, TaskLinks,
};

fn unknown_group(group: &GroupId) -> ApiError {
    ApiError::not_found("unknown_group", format!("no group {group}"))
}

impl Core {
    pub fn tree(&self) -> ProjectTree {
        lock(&self.global).state().tree.clone()
    }

    pub fn check_group(&self, group: &GroupId) -> ApiResult<()> {
        if self.tree().groups.contains_key(group) {
            return Ok(());
        }
        Err(unknown_group(group))
    }

    /// Makes a group in `parent` and puts `projects` in it.
    pub fn create_group(
        &self,
        name: &str,
        parent: Option<GroupId>,
        projects: Vec<ProjectId>,
    ) -> ApiResult<GroupId> {
        let name = group_name(name)?;
        if let Some(parent) = &parent {
            self.check_group(parent)?;
        }
        for project in &projects {
            self.project(project)?;
        }
        let group = GroupId::new();
        self.append_global(GlobalEvent::GroupCreated {
            group: group.clone(),
            name,
            parent,
            groups: Vec::new(),
            projects,
        })?;
        Ok(group)
    }

    pub fn rename_group(&self, group: &GroupId, name: &str) -> ApiResult<()> {
        self.check_group(group)?;
        self.append_global(GlobalEvent::GroupRenamed {
            group: group.clone(),
            name: group_name(name)?,
        })?;
        Ok(())
    }

    /// Moves a group into another one, or to the top of the tree.
    pub fn move_group(&self, group: &GroupId, parent: Option<GroupId>) -> ApiResult<()> {
        self.check_group(group)?;
        if let Some(parent) = &parent {
            self.check_group(parent)?;
            if self.tree().is_within(parent, group) {
                return Err(ApiError::invalid(
                    "group_cycle",
                    "a group cannot go inside itself",
                ));
            }
        }
        self.append_global(GlobalEvent::GroupMoved {
            group: group.clone(),
            parent,
        })?;
        Ok(())
    }

    pub fn place_project(&self, project: &ProjectId, group: Option<GroupId>) -> ApiResult<()> {
        self.project(project)?;
        if let Some(group) = &group {
            self.check_group(group)?;
        }
        self.append_global(GlobalEvent::ProjectPlaced {
            project: project.clone(),
            group,
        })?;
        Ok(())
    }

    /// Undoes a group: what it held goes up one level. The tasks linked to it keep the
    /// projects they covered, linked one by one: their agents never gain nor lose a folder.
    pub fn remove_group(&self, group: &GroupId) -> ApiResult<RemovedGroup> {
        let tree = self.tree();
        let mut removed = tree.removal(group).ok_or_else(|| unknown_group(group))?;
        // The links first: a stop in the middle leaves a group with fewer tasks, never a task
        // that lost its projects.
        for (task, record) in &self.board().tasks {
            if !record.groups.contains(group) {
                continue;
            }
            let mut projects = record.own_projects.clone();
            projects.extend(tree.scope(group));
            let others = record.groups.iter().filter(|g| *g != group);
            self.append_task(
                task,
                TaskEvent::ProjectsLinked {
                    projects,
                    groups: others.cloned().collect(),
                },
            )?;
            removed.tasks.push(TaskLinks {
                task: task.clone(),
                projects: record.own_projects.clone(),
                groups: record.groups.clone(),
            });
        }
        self.append_global(GlobalEvent::GroupRemoved {
            group: group.clone(),
        })?;
        Ok(removed)
    }

    /// Takes back [`Self::remove_group`]. What moved or went away since stays as it is.
    pub fn restore_group(&self, removed: &RemovedGroup) -> ApiResult<()> {
        let tree = self.tree();
        if tree.groups.contains_key(&removed.group) {
            return Err(ApiError::conflict(
                "group_exists",
                format!("the group {} is there", removed.group),
            ));
        }
        let name = group_name(&removed.name)?;
        let mut removed = tree.still_there(removed);
        removed.projects.retain(|p| self.project(p).is_ok());
        self.append_global(GlobalEvent::GroupCreated {
            group: removed.group,
            name,
            parent: removed.parent,
            groups: removed.groups,
            projects: removed.projects,
        })?;
        for links in removed.tasks {
            if self.task(&links.task).is_ok() {
                self.append_task(
                    &links.task,
                    TaskEvent::ProjectsLinked {
                        projects: links.projects,
                        groups: links.groups,
                    },
                )?;
            }
        }
        Ok(())
    }
}

fn group_name(name: &str) -> ApiResult<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(ApiError::invalid("empty_name", "the name is empty"));
    }
    Ok(name.to_owned())
}
