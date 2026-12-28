//! The global journal and the projects.

use crate::error::{ApiError, ApiResult};
use honeypot_core::{
    EventEnvelope, GlobalEvent, GlobalState, ProjectEvent, ProjectId, ProjectState,
};
use std::sync::{Arc, Mutex};

use super::{Core, Frame, Journal, lock};

pub struct ProjectRuntime {
    pub(super) journal: Mutex<Journal<ProjectState>>,
}

impl ProjectRuntime {
    pub fn state(&self) -> ProjectState {
        lock(&self.journal).state().clone()
    }
}

impl Core {
    // -- global journal -----------------------------------------------------

    pub fn global_state(&self) -> GlobalState {
        lock(&self.global).state().clone()
    }

    pub fn append_global(&self, event: GlobalEvent) -> ApiResult<EventEnvelope<GlobalEvent>> {
        let envelope = lock(&self.global).append(event)?;
        // The to-do order and the groups are part of the board.
        if !matches!(
            &envelope.event,
            GlobalEvent::QuotaExhausted { .. }
                | GlobalEvent::QuotaRestored { .. }
                | GlobalEvent::DevicePaired { .. }
                | GlobalEvent::DeviceRevoked { .. }
                | GlobalEvent::ProjectAdded { .. }
        ) {
            self.refresh_board();
        }
        if !self.has_subscribers() {
            return Ok(envelope);
        }
        self.publish(Frame::GlobalEvent {
            envelope: serde_json::to_value(&envelope).map_err(ApiError::internal)?,
        });
        Ok(envelope)
    }

    /// Adds a project of the catalog to the active list and opens its journal.
    pub fn add_project(&self, id: &ProjectId) -> ApiResult<bool> {
        let catalog = self.catalog();
        let Some(entry) = catalog.projects.get(id.as_str()) else {
            return Err(ApiError::not_found(
                "unknown_project",
                format!("no project {id} in the root folder"),
            ));
        };
        if lock(&self.global).state().projects.contains_key(id) {
            return Ok(false);
        }
        self.open_project(id)?;
        self.append_global(GlobalEvent::ProjectAdded {
            project: id.clone(),
            home_dir: entry.home_dir.clone(),
        })?;
        Ok(true)
    }

    pub fn remove_project(&self, id: &ProjectId) -> ApiResult<()> {
        self.project(id)?;
        let live = self
            .engine
            .open_executions()
            .into_iter()
            .any(|e| self.exec_ref(&e).is_some_and(|r| r.project == *id));
        if live {
            return Err(ApiError::conflict(
                "project_busy",
                format!("project {id} has running executions"),
            ));
        }
        self.append_global(GlobalEvent::ProjectRemoved {
            project: id.clone(),
        })?;
        if let Some(runtime) = lock(&self.projects).remove(id) {
            let mut journal = lock(&runtime.journal);
            let mut digests = lock(&self.chat_digests);
            for chat in journal.state().chats.keys() {
                digests.remove(chat);
                self.recent.forget(&self.layout.chat_events(id, chat));
            }
            drop(digests);
            let _ = journal.snapshot();
        }
        Ok(())
    }

    // -- project journals ---------------------------------------------------

    /// The runtime of an **added** project.
    pub fn project(&self, id: &ProjectId) -> ApiResult<Arc<ProjectRuntime>> {
        lock(&self.projects).get(id).cloned().ok_or_else(|| {
            ApiError::not_found("unknown_project", format!("project {id} is not added"))
        })
    }

    pub fn project_ids(&self) -> Vec<ProjectId> {
        let mut ids: Vec<ProjectId> = lock(&self.projects).keys().cloned().collect();
        ids.sort();
        ids
    }

    /// The projects whose journal is open (added to the service).
    pub fn open_projects(&self) -> Vec<ProjectId> {
        let mut ids: Vec<ProjectId> = lock(&self.projects).keys().cloned().collect();
        ids.sort();
        ids
    }

    pub fn project_state(&self, id: &ProjectId) -> ApiResult<ProjectState> {
        Ok(self.project(id)?.state())
    }

    pub fn append_project(
        &self,
        id: &ProjectId,
        event: ProjectEvent,
    ) -> ApiResult<EventEnvelope<ProjectEvent>> {
        let runtime = self.project(id)?;
        let envelope = lock(&runtime.journal).append(event)?;
        if !self.has_subscribers() {
            return Ok(envelope);
        }
        self.publish(Frame::ProjectEvent {
            project: id.clone(),
            envelope: serde_json::to_value(&envelope).map_err(ApiError::internal)?,
        });
        Ok(envelope)
    }
}
