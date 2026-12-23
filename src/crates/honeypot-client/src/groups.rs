//! The groups the projects are arranged in, and what a task is linked to: projects, groups.
//!
//! [`GroupsClient`] is a supertrait of [`super::ServiceClient`]; the HTTP and cached
//! implementations live here, the demo one in `mock/groups.rs`.

use honeypot_core::{GroupId, ProjectId, ProjectTree, RemovedGroup};
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value as Json, json};

use super::cache::{CachedClient, Key, Value};
use super::http::{HttpClient, segment};
use super::{ClientError, ClientResult};

/// What the human linked to a task. A group covers every project inside it, now and later.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Links {
    /// The main one first.
    pub projects: Vec<ProjectId>,
    pub groups: Vec<GroupId>,
}

impl Links {
    pub fn is_empty(&self) -> bool {
        self.projects.is_empty() && self.groups.is_empty()
    }

    /// Every project covered, the main one first.
    pub fn scope(&self, tree: &ProjectTree) -> Vec<ProjectId> {
        honeypot_core::groups::task_scope(tree, &self.projects, &self.groups)
    }
}

impl From<Vec<ProjectId>> for Links {
    fn from(projects: Vec<ProjectId>) -> Self {
        Self {
            projects,
            groups: Vec::new(),
        }
    }
}

fn unknown<T>() -> ClientResult<T> {
    Err(ClientError::NotFound("groups".into()))
}

/// The calls on the groups. Defaults: no group (test clients).
pub trait GroupsClient {
    fn project_tree(&self) -> ClientResult<ProjectTree> {
        Ok(ProjectTree::default())
    }
    /// Makes a group in `parent` (`None`: at the top) and puts `projects` in it.
    fn create_group(
        &self,
        _name: &str,
        _parent: Option<&GroupId>,
        _projects: &[ProjectId],
    ) -> ClientResult<GroupId> {
        unknown()
    }
    fn rename_group(&self, _group: &GroupId, _name: &str) -> ClientResult<()> {
        unknown()
    }
    fn move_group(&self, _group: &GroupId, _parent: Option<&GroupId>) -> ClientResult<()> {
        unknown()
    }
    /// Puts a project in a group, or out of the groups.
    fn place_project(&self, _project: &ProjectId, _group: Option<&GroupId>) -> ClientResult<()> {
        unknown()
    }
    /// Undoes a group: what it held goes up one level. The answer takes it back.
    fn remove_group(&self, _group: &GroupId) -> ClientResult<RemovedGroup> {
        unknown()
    }
    fn restore_group(&self, _removed: &RemovedGroup) -> ClientResult<()> {
        unknown()
    }
}

// ---------------------------------------------------------------- HTTP

#[derive(Deserialize)]
struct Created {
    id: GroupId,
}

fn group_path(group: &GroupId) -> String {
    format!("/groups/{}", segment(group.as_str()))
}

fn read<T: serde::de::DeserializeOwned>(text: &str) -> ClientResult<T> {
    serde_json::from_str(text).map_err(|e| ClientError::BadResponse(e.to_string()))
}

impl HttpClient {
    fn change_tree(&self, method: Method, path: &str, body: &Json) -> ClientResult<()> {
        self.send(method, path, Some(body)).map(|_| ())
    }
}

impl GroupsClient for HttpClient {
    fn project_tree(&self) -> ClientResult<ProjectTree> {
        self.get("/groups")
    }

    fn create_group(
        &self,
        name: &str,
        parent: Option<&GroupId>,
        projects: &[ProjectId],
    ) -> ClientResult<GroupId> {
        let body = json!({ "name": name, "parent": parent, "projects": projects });
        let text = self.send(Method::POST, "/groups", Some(&body))?;
        Ok(read::<Created>(&text)?.id)
    }

    fn rename_group(&self, group: &GroupId, name: &str) -> ClientResult<()> {
        self.change_tree(Method::PATCH, &group_path(group), &json!({ "name": name }))
    }

    fn move_group(&self, group: &GroupId, parent: Option<&GroupId>) -> ClientResult<()> {
        let path = format!("{}/place", group_path(group));
        self.change_tree(Method::PUT, &path, &json!({ "group": parent }))
    }

    fn place_project(&self, project: &ProjectId, group: Option<&GroupId>) -> ClientResult<()> {
        let path = format!("/projects/{}/place", segment(project.as_str()));
        self.change_tree(Method::PUT, &path, &json!({ "group": group }))
    }

    fn remove_group(&self, group: &GroupId) -> ClientResult<RemovedGroup> {
        read(&self.send(Method::DELETE, &group_path(group), None)?)
    }

    fn restore_group(&self, removed: &RemovedGroup) -> ClientResult<()> {
        self.change_tree(Method::POST, "/groups/restore", &json!(removed))
    }
}

// ---------------------------------------------------------------- cache

impl GroupsClient for CachedClient {
    fn project_tree(&self) -> ClientResult<ProjectTree> {
        self.read(Key::Groups, |v| match v {
            Value::Groups(tree) => Some(tree.clone()),
            _ => None,
        })
    }

    fn create_group(
        &self,
        name: &str,
        parent: Option<&GroupId>,
        projects: &[ProjectId],
    ) -> ClientResult<GroupId> {
        self.wrote(self.inner().create_group(name, parent, projects))
    }

    fn rename_group(&self, group: &GroupId, name: &str) -> ClientResult<()> {
        self.wrote(self.inner().rename_group(group, name))
    }

    fn move_group(&self, group: &GroupId, parent: Option<&GroupId>) -> ClientResult<()> {
        self.wrote(self.inner().move_group(group, parent))
    }

    fn place_project(&self, project: &ProjectId, group: Option<&GroupId>) -> ClientResult<()> {
        self.wrote(self.inner().place_project(project, group))
    }

    fn remove_group(&self, group: &GroupId) -> ClientResult<RemovedGroup> {
        self.wrote(self.inner().remove_group(group))
    }

    fn restore_group(&self, removed: &RemovedGroup) -> ClientResult<()> {
        self.wrote(self.inner().restore_group(removed))
    }
}
