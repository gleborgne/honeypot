//! Data the shell shows on every screen: projects, counters, tasks and the inbox. It is a plain
//! cache of what the service said; the screens never edit it, they call the client and refresh.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use honeypot_core::accounts::AccountsView;
use honeypot_core::{ProjectId, ProjectTree, TaskId};

use honeypot_client::board::BoardTask;
use honeypot_client::*;
use honeypot_ui::images::Thumbs;
use honeypot_view::namesakes;

/// What the banner says.
#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    pub text: String,
    /// The technical reason, shown on demand.
    pub detail: Option<String>,
}

impl From<String> for Problem {
    fn from(text: String) -> Self {
        Self { text, detail: None }
    }
}

impl From<ClientError> for Problem {
    fn from(error: ClientError) -> Self {
        Self {
            text: error.to_string(),
            detail: error.detail(),
        }
    }
}

pub struct Store {
    pub client: Arc<dyn ServiceClient>,
    pub projects: Vec<ProjectSummary>,
    /// The groups the projects are arranged in.
    pub tree: ProjectTree,
    /// The name of each project, with its group when another has the same.
    names: BTreeMap<ProjectId, String>,
    pub counters: Counters,
    pub tasks: Vec<TaskCard>,
    /// The same tasks as the board sees them, the closed ones included.
    pub board: Vec<BoardTask>,
    pub inbox: Vec<Decision>,
    /// Tasks deleted here: the cache still answers them until it has read the lists again.
    deleted: HashSet<TaskId>,
    /// Why the last action was refused, shown in a banner until the human closes it or acts
    /// again.
    pub error: Option<Problem>,
    /// Why the last read failed, shown until a refresh succeeds.
    pub read_error: Option<Problem>,
    /// The problem whose detail is unfolded in the banner.
    pub detail_open: Option<Problem>,
    /// The live event stream is down (translated reason); cleared when it comes back.
    pub connection: Option<String>,
    /// Images of the conversations (thumbnails).
    pub thumbs: Thumbs,
    /// The concierge (spec §17); `None` when this service has none.
    pub concierge: Option<honeypot_client::concierge::ConciergeView>,
    /// The accounts of the harnesses and what is left of them (spec §14).
    pub accounts: AccountsView,
}

impl Store {
    pub fn new(client: Arc<dyn ServiceClient>) -> Self {
        let mut store = Self {
            thumbs: Thumbs::new(Arc::clone(&client)),
            client,
            projects: vec![],
            tree: ProjectTree::default(),
            names: BTreeMap::new(),
            counters: Counters::default(),
            tasks: vec![],
            board: vec![],
            inbox: vec![],
            deleted: HashSet::new(),
            error: None,
            read_error: None,
            detail_open: None,
            connection: None,
            concierge: None,
            accounts: AccountsView::default(),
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
        if let Some(v) = self.keep(self.client.project_tree()) {
            self.tree = v;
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
        if let Some(v) = self.keep(self.client.accounts()) {
            self.accounts = v;
        }
        self.hide_deleted();
        self.tell_namesakes_apart();
    }

    /// The service gives each task the bare name of its project: two "apis" would look the same.
    fn tell_namesakes_apart(&mut self) {
        self.names = namesakes::full_names(&self.projects, &self.tree);
        for task in &mut self.tasks {
            if let Some(name) = self.names.get(&task.project) {
                task.project_name.clone_from(name);
            }
        }
        for task in &mut self.board {
            let first = task.own_projects.first();
            if let Some(name) = first.and_then(|id| self.names.get(id)) {
                task.project_name = Some(name.clone());
            }
        }
        for decision in &mut self.inbox {
            if let Some(name) = self.names.get(&decision.project) {
                decision.project_name.clone_from(name);
            }
        }
    }

    /// A task was just deleted: it leaves the lists at once, and for good.
    pub fn forget_task(&mut self, task: &TaskId) {
        self.deleted.insert(task.clone());
        self.hide_deleted();
    }

    fn hide_deleted(&mut self) {
        let deleted = &self.deleted;
        self.tasks.retain(|t| !deleted.contains(&t.id));
        self.board.retain(|t| !deleted.contains(&t.id));
        self.inbox.retain(|d| !deleted.contains(&d.task));
    }

    /// Value of an action; a refusal stays in the banner. `Loading`: the answer never came.
    pub fn acted<T>(&mut self, result: ClientResult<T>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(ClientError::Loading) => None,
            Err(error) => {
                self.error = Some(error.into());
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
                self.read_error = Some(error.into());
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

    /// Name of a project, with its group when another has the same; its id when it has none.
    pub fn project_name(&self, id: &ProjectId) -> String {
        let name = self.names.get(id).cloned();
        name.unwrap_or_else(|| id.to_string())
    }
}
