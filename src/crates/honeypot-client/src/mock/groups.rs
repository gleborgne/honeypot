//! The groups of the demo. They live in memory, like the rest.

use honeypot_core::{GroupId, ProjectId, ProjectTree, RemovedGroup, TaskLinks};

use super::MockClient;
use crate::{ClientError, ClientResult, GroupsClient, Links};

/// The groups of the mockups: one inside another, and a project left out (`api`).
pub(super) fn sample_tree() -> ProjectTree {
    let mut tree = ProjectTree::default();
    let ids = |list: &[&str]| -> Vec<ProjectId> { list.iter().map(|p| (*p).into()).collect() };
    let inwink = GroupId::from("g-inwink");
    let projects = ids(&["inwink-front", "api-events"]);
    tree.create(&inwink, "inwink", None, &[], &projects);
    let sites = ids(&["site-web"]);
    tree.create(&"g-sites".into(), "Sites", Some(&inwink), &[], &sites);
    let own = ids(&["honeypot"]);
    tree.create(&"g-perso".into(), "Perso", None, &[], &own);
    tree
}

fn check(tree: &ProjectTree, group: Option<&GroupId>) -> ClientResult<()> {
    match group {
        Some(group) if !tree.groups.contains_key(group) => Err(refused("unknown_group")),
        _ => Ok(()),
    }
}

fn refused(code: &str) -> ClientError {
    ClientError::Api {
        code: code.into(),
        message: code.into(),
    }
}

fn name(text: &str) -> ClientResult<&str> {
    Some(text.trim())
        .filter(|n| !n.is_empty())
        .ok_or_else(|| refused("empty_name"))
}

impl MockClient {
    /// Changes the tree, then tells the screens.
    fn change_tree(&self, change: impl FnOnce(&mut ProjectTree)) {
        let mut s = self.lock();
        change(&mut s.tree);
        s.changed();
    }
}

impl GroupsClient for MockClient {
    fn project_tree(&self) -> ClientResult<ProjectTree> {
        Ok(self.lock().tree.clone())
    }

    fn create_group(
        &self,
        text: &str,
        parent: Option<&GroupId>,
        projects: &[ProjectId],
    ) -> ClientResult<GroupId> {
        check(&self.lock().tree, parent)?;
        let group = GroupId::new();
        let name = name(text)?;
        self.change_tree(|tree| tree.create(&group, name, parent, &[], projects));
        Ok(group)
    }

    fn rename_group(&self, group: &GroupId, text: &str) -> ClientResult<()> {
        check(&self.lock().tree, Some(group))?;
        let name = name(text)?;
        self.change_tree(|tree| tree.rename(group, name));
        Ok(())
    }

    fn move_group(&self, group: &GroupId, parent: Option<&GroupId>) -> ClientResult<()> {
        {
            let s = self.lock();
            check(&s.tree, Some(group))?;
            check(&s.tree, parent)?;
            if parent.is_some_and(|p| s.tree.is_within(p, group)) {
                return Err(refused("group_cycle"));
            }
        }
        self.change_tree(|tree| tree.move_group(group, parent));
        Ok(())
    }

    fn place_project(&self, project: &ProjectId, group: Option<&GroupId>) -> ClientResult<()> {
        check(&self.lock().tree, group)?;
        self.change_tree(|tree| tree.place(project, group));
        Ok(())
    }

    fn remove_group(&self, group: &GroupId) -> ClientResult<RemovedGroup> {
        let mut s = self.lock();
        let mut removed = s
            .tree
            .removal(group)
            .ok_or_else(|| refused("unknown_group"))?;
        let scope = s.tree.scope(group);
        for (task, links) in &mut s.board.links {
            if !links.groups.contains(group) {
                continue;
            }
            removed.tasks.push(TaskLinks {
                task: task.clone(),
                projects: links.projects.clone(),
                groups: links.groups.clone(),
            });
            links.groups.retain(|g| g != group);
            for project in &scope {
                if !links.projects.contains(project) {
                    links.projects.push(project.clone());
                }
            }
        }
        s.tree.remove(group);
        s.changed();
        Ok(removed)
    }

    fn restore_group(&self, removed: &RemovedGroup) -> ClientResult<()> {
        let mut s = self.lock();
        let r = s.tree.still_there(removed);
        s.tree
            .create(&r.group, &r.name, r.parent.as_ref(), &r.groups, &r.projects);
        for links in r.tasks {
            let back = Links {
                projects: links.projects,
                groups: links.groups,
            };
            s.board.links.insert(links.task, back);
        }
        s.changed();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use honeypot_core::TaskId;

    use super::*;
    use crate::BoardClient;
    use crate::board::NewTask;

    #[test]
    fn a_task_of_a_group_follows_it_and_keeps_its_projects_when_it_is_undone() {
        let client = MockClient::new();
        let group = GroupId::from("g-sites");
        let links = Links {
            groups: vec![group.clone()],
            ..Links::default()
        };
        let task = client
            .add_task(NewTask {
                title: "Partout".into(),
                links: links.clone(),
                ..NewTask::default()
            })
            .unwrap();
        client.place_project(&"api".into(), Some(&group)).unwrap();
        let read = |task: &TaskId| client.board_task(task).unwrap();
        assert_eq!(read(&task).projects, ["api".into(), "site-web".into()]);

        let removed = client.remove_group(&group).unwrap();
        assert_eq!(read(&task).links().groups, []);
        assert_eq!(read(&task).projects, ["api".into(), "site-web".into()]);
        client.restore_group(&removed).unwrap();
        assert_eq!(read(&task).links(), links);
    }

    #[test]
    fn a_group_stays_out_of_itself() {
        let client = MockClient::new();
        let refused = client.move_group(&"g-inwink".into(), Some(&"g-sites".into()));
        assert!(matches!(refused, Err(ClientError::Api { code, .. }) if code == "group_cycle"));
    }
}
