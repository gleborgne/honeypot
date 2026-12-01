//! State of a project journal: tasks, their executions and dependencies, chats.
//!
//! The status of an execution lives in **its own** journal (one event = one line in a
//! single file), so the kanban column of a task is computed by combining this state
//! with the execution states: see [`ProjectState::kanban_column`].

use std::collections::{BTreeMap, BTreeSet};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::Projection;
use crate::event::{EventEnvelope, ProjectEvent};
use crate::{ChatId, ExecutionId, ExecutionStatus, HarnessKind, KanbanColumn, TaskId};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProjectState {
    pub tasks: BTreeMap<TaskId, TaskRecord>,
    pub chats: BTreeMap<ChatId, ChatRecord>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskRecord {
    pub title: String,
    pub description: String,
    pub success_criteria: Vec<String>,
    pub ticket_url: Option<String>,
    pub external_content: bool,
    /// Tasks that must be done before this one can start (§8).
    pub depends_on: BTreeSet<TaskId>,
    /// Executions of the task, oldest first.
    pub executions: Vec<ExecutionRef>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecutionRef {
    pub execution: ExecutionId,
    pub orchestration: String,
    pub created_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatRecord {
    pub harness: HarnessKind,
    pub model: Option<String>,
    pub created_at: Timestamp,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
}

impl TaskRecord {
    /// The most recent execution, which drives the kanban column.
    pub fn latest_execution(&self) -> Option<&ExecutionId> {
        self.executions.last().map(|e| &e.execution)
    }
}

impl ProjectState {
    /// Kanban column of `task` (`None` if the task does not exist).
    ///
    /// `status_of` gives the current status of an execution (from its
    /// `ExecutionState::status`); an execution without a known state counts as queued.
    pub fn kanban_column(
        &self,
        task: &TaskId,
        status_of: impl Fn(&ExecutionId) -> Option<ExecutionStatus>,
    ) -> Option<KanbanColumn> {
        let record = self.tasks.get(task)?;
        let status = record
            .latest_execution()
            .map(|e| status_of(e).unwrap_or(ExecutionStatus::Queued));
        Some(KanbanColumn::from_execution(status))
    }

    /// A task is blocked while one of its dependencies is not done (§8:
    /// "stays in To do with a blocked badge").
    pub fn is_blocked(
        &self,
        task: &TaskId,
        status_of: impl Fn(&ExecutionId) -> Option<ExecutionStatus>,
    ) -> bool {
        let Some(record) = self.tasks.get(task) else {
            return false;
        };
        record.depends_on.iter().any(|dep| {
            self.kanban_column(dep, &status_of)
                .is_some_and(|c| c != KanbanColumn::Done)
        })
    }
}

impl Projection for ProjectState {
    type Event = ProjectEvent;
    const STATE_VERSION: u32 = 1;

    fn apply(&mut self, envelope: &EventEnvelope<ProjectEvent>) {
        let ts = envelope.ts;
        match &envelope.event {
            ProjectEvent::TaskCreated {
                task,
                title,
                description,
                success_criteria,
                ticket_url,
                external_content,
            } => {
                self.tasks.insert(
                    task.clone(),
                    TaskRecord {
                        title: title.clone(),
                        description: description.clone(),
                        success_criteria: success_criteria.clone(),
                        ticket_url: ticket_url.clone(),
                        external_content: *external_content,
                        depends_on: BTreeSet::new(),
                        executions: Vec::new(),
                        created_at: ts,
                        updated_at: ts,
                    },
                );
            }
            ProjectEvent::TaskUpdated {
                task,
                title,
                description,
                success_criteria,
            } => {
                if let Some(record) = self.tasks.get_mut(task) {
                    if let Some(title) = title {
                        record.title.clone_from(title);
                    }
                    if let Some(description) = description {
                        record.description.clone_from(description);
                    }
                    if let Some(criteria) = success_criteria {
                        record.success_criteria.clone_from(criteria);
                    }
                    record.updated_at = ts;
                }
            }
            ProjectEvent::ExecutionCreated {
                task,
                execution,
                orchestration,
            } => {
                if let Some(record) = self.tasks.get_mut(task) {
                    record.executions.push(ExecutionRef {
                        execution: execution.clone(),
                        orchestration: orchestration.clone(),
                        created_at: ts,
                    });
                    record.updated_at = ts;
                }
            }
            ProjectEvent::ChatCreated {
                chat,
                harness,
                model,
                agent,
                title,
            } => {
                self.chats.insert(
                    chat.clone(),
                    ChatRecord {
                        harness: *harness,
                        model: model.clone(),
                        created_at: ts,
                        agent: agent.clone(),
                        title: title.clone(),
                    },
                );
            }
            ProjectEvent::TaskDeleted { task } => {
                self.tasks.remove(task);
                for record in self.tasks.values_mut() {
                    record.depends_on.remove(task);
                }
            }
            ProjectEvent::TaskDependencyAdded { task, depends_on } => {
                if task != depends_on
                    && self.tasks.contains_key(depends_on)
                    && let Some(record) = self.tasks.get_mut(task)
                {
                    record.depends_on.insert(depends_on.clone());
                    record.updated_at = ts;
                }
            }
            ProjectEvent::TaskDependencyRemoved { task, depends_on } => {
                if let Some(record) = self.tasks.get_mut(task) {
                    record.depends_on.remove(depends_on);
                    record.updated_at = ts;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projection::test_util::envelopes;

    fn created(id: &str) -> ProjectEvent {
        ProjectEvent::TaskCreated {
            task: id.into(),
            title: format!("Task {id}"),
            description: String::new(),
            success_criteria: vec![],
            ticket_url: None,
            external_content: false,
        }
    }

    #[test]
    fn tasks_executions_and_dependencies() {
        let events = envelopes(vec![
            created("a"),
            created("b"),
            ProjectEvent::TaskDependencyAdded {
                task: "b".into(),
                depends_on: "a".into(),
            },
            ProjectEvent::ExecutionCreated {
                task: "a".into(),
                execution: "e1".into(),
                orchestration: "default".into(),
            },
            ProjectEvent::ExecutionCreated {
                task: "a".into(),
                execution: "e2".into(),
                orchestration: "default".into(),
            },
            ProjectEvent::TaskUpdated {
                task: "a".into(),
                title: Some("Renamed".into()),
                description: None,
                success_criteria: None,
            },
        ]);
        let state = ProjectState::replay(&events);
        let a = TaskId::from("a");
        let b = TaskId::from("b");
        assert_eq!(state.tasks[&a].title, "Renamed");
        assert_eq!(
            state.tasks[&a].latest_execution(),
            Some(&ExecutionId::from("e2"))
        );

        // Latest execution drives the column; the older one is ignored.
        let status = |e: &ExecutionId| match e.as_str() {
            "e1" => Some(ExecutionStatus::Failed),
            _ => Some(ExecutionStatus::WaitingReview),
        };
        assert_eq!(
            state.kanban_column(&a, status),
            Some(KanbanColumn::ToReview)
        );
        assert_eq!(state.kanban_column(&b, status), Some(KanbanColumn::Todo));
        assert!(state.is_blocked(&b, status));
        assert!(!state.is_blocked(&b, |_| Some(ExecutionStatus::Succeeded)));
        // Unknown execution state: counted as in progress.
        assert_eq!(
            state.kanban_column(&a, |_| None),
            Some(KanbanColumn::InProgress)
        );
    }

    #[test]
    fn deleting_a_task_drops_dependencies_on_it() {
        let events = envelopes(vec![
            created("a"),
            created("b"),
            ProjectEvent::TaskDependencyAdded {
                task: "b".into(),
                depends_on: "a".into(),
            },
            ProjectEvent::TaskDeleted { task: "a".into() },
        ]);
        let state = ProjectState::replay(&events);
        assert!(state.tasks[&TaskId::from("b")].depends_on.is_empty());
    }
}
