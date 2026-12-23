//! Events of the global journal: the projects and their groups, the quotas, the devices.

use std::path::PathBuf;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::EventPayload;
use crate::{DeviceId, GroupId, HarnessKind, ProjectId, TaskId};

/// Global journal, minimal: whatever does not depend on any project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum GlobalEvent {
    ProjectAdded {
        project: ProjectId,
        home_dir: PathBuf,
    },
    ProjectRemoved {
        project: ProjectId,
    },
    QuotaExhausted {
        harness: HarnessKind,
        account: Option<String>,
        /// Reset time announced by the harness, if known.
        resets_at: Option<Timestamp>,
    },
    QuotaRestored {
        harness: HarnessKind,
        account: Option<String>,
    },
    /// A mobile device was paired with the service (§12).
    DevicePaired {
        device: DeviceId,
        #[serde(default)]
        name: String,
    },
    DeviceRevoked {
        device: DeviceId,
    },
    /// Priority order of the To-do column (§8, drag and drop): `order` lists tasks from
    /// the most to the least urgent. Tasks it leaves out keep their creation order, after.
    TodoReordered {
        order: Vec<TaskId>,
    },
    /// A group of projects was made; `groups` and `projects` go into it.
    GroupCreated {
        group: GroupId,
        name: String,
        /// The group it sits in; `None` at the top of the tree.
        #[serde(default)]
        parent: Option<GroupId>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        groups: Vec<GroupId>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        projects: Vec<ProjectId>,
    },
    GroupRenamed {
        group: GroupId,
        name: String,
    },
    GroupMoved {
        group: GroupId,
        #[serde(default)]
        parent: Option<GroupId>,
    },
    /// The group was undone: what it held goes up one level.
    GroupRemoved {
        group: GroupId,
    },
    /// A project goes in a group; `None`: at the top of the tree.
    ProjectPlaced {
        project: ProjectId,
        #[serde(default)]
        group: Option<GroupId>,
    },
}

impl EventPayload for GlobalEvent {
    const SCHEMA_VERSION: u32 = 1;
}
