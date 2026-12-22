//! Data the shell shows on every screen: projects, counters, tasks and the inbox. It is a plain
//! cache of what the service said; the screens never edit it, they call the client and refresh.

use std::sync::Arc;

use honeypot_core::ProjectId;

use crate::client::board::BoardTask;
use crate::client::*;
use crate::images::Thumbs;

pub struct Store {
    pub client: Arc<dyn ServiceClient>,
    pub projects: Vec<ProjectSummary>,
    pub counters: Counters,
    pub tasks: Vec<TaskCard>,
    /// The same tasks as the board sees them, the closed ones included.
    pub board: Vec<BoardTask>,
    pub inbox: Vec<Decision>,
    /// Why the last action was refused, shown in a banner until the human closes it or acts
    /// again.
    pub error: Option<String>,
    /// Why the last read failed, shown until a refresh succeeds.
    pub read_error: Option<String>,
    /// The live event stream is down (translated reason); cleared when it comes back.
    pub connection: Option<String>,
    /// Images of the conversations (thumbnails).
    pub thumbs: Thumbs,
    /// The concierge (spec §17); `None` when this service has none.
    pub concierge: Option<crate::client::concierge::ConciergeView>,
}

impl Store {
    pub fn new(client: Arc<dyn ServiceClient>) -> Self {
        let mut store = Self {
            thumbs: Thumbs::new(Arc::clone(&client)),
            client,
            projects: vec![],
            counters: Counters::default(),
            tasks: vec![],
            board: vec![],
            inbox: vec![],
            error: None,
            read_error: None,
            connection: None,
            concierge: None,
        };
        store.refresh();
        store
    }

    /// Reloads everything the shell shows. Errors are kept for the banner, the old data stays.
    pub fn refresh(&mut self) {
        self.read_error = None;
        if let Some(v) = self.keep(self.client.projects()) {
            self.projects = v;
        }
        if let Some(v) = self.keep(self.client.counters()) {
            self.counters = v;
        }
        if let Some(v) = self.keep(self.client.kanban()) {
            self.tasks = v;
        }
        if let Some(v) = self.keep(self.client.board()) {
            self.board = v;
        }
        if let Some(v) = self.keep(self.client.inbox()) {
            self.inbox = v;
        }
        if let Some(v) = self.keep(self.client.concierge()) {
            self.concierge = v;
        }
    }

    /// Value of an action; a refusal stays in the banner. `Loading`: the answer never came.
    pub fn acted<T>(&mut self, result: ClientResult<T>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(ClientError::Loading) => None,
            Err(error) => {
                self.error = Some(error.to_string());
                None
            }
        }
    }

    /// Value of a read; on error remembers the message and returns `None`. `Loading` is not an
    /// error: the value comes with the next `Changed` event.
    pub fn keep<T>(&mut self, result: ClientResult<T>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(ClientError::Loading) => None,
            Err(error) => {
                self.read_error = Some(error.to_string());
                None
            }
        }
    }

    pub fn task(&self, id: &honeypot_core::TaskId) -> Option<&TaskCard> {
        self.tasks.iter().find(|t| &t.id == id)
    }

    pub fn board_task(&self, id: &honeypot_core::TaskId) -> Option<&BoardTask> {
        self.board.iter().find(|t| &t.id == id)
    }

    /// Name of a project, its id when it has none.
    pub fn project_name(&self, id: &ProjectId) -> String {
        self.projects
            .iter()
            .find(|p| &p.id == id)
            .map_or_else(|| id.to_string(), ProjectSummary::label)
    }

    /// Decisions of the project filter (`None` = all projects).
    pub fn inbox_of<'a>(
        &'a self,
        project: Option<&'a ProjectId>,
    ) -> impl Iterator<Item = &'a Decision> {
        self.inbox
            .iter()
            .filter(move |d| project.is_none_or(|p| &d.project == p))
    }
}
