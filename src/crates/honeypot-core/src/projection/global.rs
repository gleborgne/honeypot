//! State of the global journal: projects, paired devices, quota.

use std::collections::BTreeMap;
use std::path::PathBuf;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::Projection;
use crate::event::{EventEnvelope, GlobalEvent};
use crate::{DeviceId, HarnessKind, ProjectId, ProjectTree, TaskId};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GlobalState {
    pub projects: BTreeMap<ProjectId, ProjectRecord>,
    pub devices: BTreeMap<DeviceId, DeviceRecord>,
    /// Harness / account pairs whose quota is currently exhausted.
    pub exhausted_quotas: Vec<QuotaBlock>,
    /// Last `TodoReordered`, as written: it may name tasks that are gone.
    #[serde(default)]
    pub todo_order: Vec<TaskId>,
    /// The groups, and the projects in them.
    #[serde(default)]
    pub tree: ProjectTree,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectRecord {
    pub home_dir: PathBuf,
    pub added_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeviceRecord {
    pub name: String,
    pub paired_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuotaBlock {
    pub harness: HarnessKind,
    pub account: Option<String>,
    pub resets_at: Option<Timestamp>,
    pub since: Timestamp,
}

impl GlobalState {
    pub fn is_quota_exhausted(&self, harness: HarnessKind, account: Option<&str>) -> bool {
        self.exhausted_quotas
            .iter()
            .any(|q| q.harness == harness && q.account.as_deref() == account)
    }
}

impl Projection for GlobalState {
    type Event = GlobalEvent;
    const STATE_VERSION: u32 = 3;

    fn apply(&mut self, envelope: &EventEnvelope<GlobalEvent>) {
        let ts = envelope.ts;
        match &envelope.event {
            GlobalEvent::ProjectAdded { project, home_dir } => {
                self.projects.insert(
                    project.clone(),
                    ProjectRecord {
                        home_dir: home_dir.clone(),
                        added_at: ts,
                    },
                );
            }
            GlobalEvent::ProjectRemoved { project } => {
                self.projects.remove(project);
                self.tree.place(project, None);
            }
            GlobalEvent::QuotaExhausted {
                harness,
                account,
                resets_at,
            } => {
                self.exhausted_quotas
                    .retain(|q| !(q.harness == *harness && q.account == *account));
                self.exhausted_quotas.push(QuotaBlock {
                    harness: *harness,
                    account: account.clone(),
                    resets_at: *resets_at,
                    since: ts,
                });
            }
            GlobalEvent::QuotaRestored { harness, account } => {
                self.exhausted_quotas
                    .retain(|q| !(q.harness == *harness && q.account == *account));
            }
            GlobalEvent::DevicePaired { device, name } => {
                self.devices.insert(
                    device.clone(),
                    DeviceRecord {
                        name: name.clone(),
                        paired_at: ts,
                    },
                );
            }
            GlobalEvent::DeviceRevoked { device } => {
                self.devices.remove(device);
            }
            GlobalEvent::TodoReordered { order } => self.todo_order.clone_from(order),
            GlobalEvent::GroupCreated {
                group,
                name,
                parent,
                groups,
                projects,
            } => {
                self.tree
                    .create(group, name, parent.as_ref(), groups, projects);
            }
            GlobalEvent::GroupRenamed { group, name } => self.tree.rename(group, name),
            GlobalEvent::GroupMoved { group, parent } => {
                self.tree.move_group(group, parent.as_ref());
            }
            GlobalEvent::GroupRemoved { group } => self.tree.remove(group),
            GlobalEvent::ProjectPlaced { project, group } => {
                self.tree.place(project, group.as_ref());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projection::test_util::envelopes;

    #[test]
    fn quota_and_projects() {
        let events = envelopes(vec![
            GlobalEvent::ProjectAdded {
                project: "p".into(),
                home_dir: "C:/p".into(),
            },
            GlobalEvent::QuotaExhausted {
                harness: HarnessKind::Claude,
                account: None,
                resets_at: None,
            },
            GlobalEvent::QuotaExhausted {
                harness: HarnessKind::Codex,
                account: Some("work".into()),
                resets_at: None,
            },
            GlobalEvent::QuotaRestored {
                harness: HarnessKind::Claude,
                account: None,
            },
        ]);
        let state = GlobalState::replay(&events);
        assert!(state.projects.contains_key(&ProjectId::from("p")));
        assert!(!state.is_quota_exhausted(HarnessKind::Claude, None));
        assert!(state.is_quota_exhausted(HarnessKind::Codex, Some("work")));
        assert!(!state.is_quota_exhausted(HarnessKind::Codex, None));
    }

    #[test]
    fn a_removed_project_leaves_its_group() {
        let added = GlobalEvent::ProjectAdded {
            project: "p".into(),
            home_dir: "C:/p".into(),
        };
        let mut events = vec![
            added.clone(),
            GlobalEvent::GroupCreated {
                group: "g".into(),
                name: "Work".into(),
                parent: None,
                groups: vec![],
                projects: vec!["p".into()],
            },
        ];
        let state = GlobalState::replay(&envelopes(events.clone()));
        assert_eq!(state.tree.scope(&"g".into()), ["p".into()]);
        events.push(GlobalEvent::ProjectRemoved {
            project: "p".into(),
        });
        events.push(added);
        let state = GlobalState::replay(&envelopes(events));
        assert!(state.tree.placed.is_empty());
        assert_eq!(state.tree.name(&"g".into()), Some("Work"));
    }
}
