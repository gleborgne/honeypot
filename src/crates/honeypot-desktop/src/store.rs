//! Data the shell shows on every screen: projects, counters, tasks and the inbox. It is a plain
//! cache of what the services said; the screens never edit it, they call a client and refresh.
//!
//! Each machine has its own [`Side`]. Only the lists of the tasks, of the board and of what waits
//! for the human are put together; `store.client`, `store.projects`, `store.accounts`… are those
//! of this computer. What concerns a task goes through [`Store::at`].

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::{Deref, DerefMut};
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::Instant;

use honeypot_core::accounts::AccountsView;
use honeypot_core::code::ProjectOrigins;
use honeypot_core::{MachineId, ProjectId, ProjectTree, RequestId, TaskId, Visit};
use jiff::Timestamp;

use honeypot_client::board::BoardTask;
use honeypot_client::link::LinkView;
use honeypot_client::tries::OpenTry;
use honeypot_client::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::images::Thumbs;
use honeypot_view::board::visits::{self, MachineVisit};
use honeypot_view::board::{KnownState, Scene};
use honeypot_view::machine_projects::Known;
use honeypot_view::namesakes;
use honeypot_view::outage::Outage;

use crate::machines::{self, Machine};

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

/// What is read again. A window that shows one task leaves out what only the main one shows.
#[derive(Clone, Copy)]
struct Reads {
    /// The counters, and since when things are new: the Board, the new task, the machines.
    app: bool,
    accounts: bool,
}

/// What one machine said.
pub struct Side {
    pub client: Arc<dyn ServiceClient>,
    pub projects: Vec<ProjectSummary>,
    /// Its projects were read once: an empty list means that it has none.
    pub projects_known: bool,
    /// The groups the projects are arranged in.
    pub tree: ProjectTree,
    /// The name of each project, with its group when another has the same.
    names: BTreeMap<ProjectId, String>,
    /// Their online repositories, read once there are several machines.
    origins: Vec<ProjectOrigins>,
    pub counters: Counters,
    /// The accounts of the harnesses and what is left of them (spec §14).
    pub accounts: AccountsView,
    /// Images of the conversations (thumbnails).
    pub thumbs: Thumbs,
    own_tasks: Vec<TaskCard>,
    own_board: Vec<BoardTask>,
    /// Its board was read once, or could not be: an empty one has no task.
    board_known: bool,
    own_inbox: Vec<Decision>,
    /// Since when its things are new; `None` when its service keeps no mark.
    own_visit: Option<Visit>,
    /// What its tasks leave the human to try.
    own_tries: Vec<OpenTry>,
}

/// Puts what was read in its place. On an error the old value stays; `Loading` is not one: the
/// value comes with the next `Changed` event.
fn take<T>(place: &mut T, read: ClientResult<T>, failed: &mut Option<ClientError>) {
    match read {
        Ok(value) => *place = value,
        Err(ClientError::Loading) => {}
        Err(error) => *failed = Some(error),
    }
}

impl Side {
    fn new(client: Arc<dyn ServiceClient>) -> Self {
        Self {
            thumbs: Thumbs::new(Arc::clone(&client)),
            client,
            projects: vec![],
            projects_known: false,
            tree: ProjectTree::default(),
            names: BTreeMap::new(),
            origins: vec![],
            counters: Counters::default(),
            accounts: AccountsView::default(),
            own_tasks: vec![],
            own_board: vec![],
            board_known: false,
            own_inbox: vec![],
            own_visit: None,
            own_tries: vec![],
        }
    }

    /// The same machine for another window: what is known is shown at once, the images are shared.
    fn beside(&self) -> Self {
        Self {
            client: Arc::clone(&self.client),
            projects: self.projects.clone(),
            projects_known: self.projects_known,
            tree: self.tree.clone(),
            names: self.names.clone(),
            origins: self.origins.clone(),
            counters: Counters::default(),
            accounts: self.accounts.clone(),
            thumbs: self.thumbs.shared(),
            own_tasks: self.own_tasks.clone(),
            own_board: self.own_board.clone(),
            board_known: self.board_known,
            own_inbox: self.own_inbox.clone(),
            own_visit: None,
            own_tries: vec![],
        }
    }

    /// Reads the lists again; says what went wrong last.
    fn refresh(&mut self, reads: Reads) -> Option<ClientError> {
        let client = Arc::clone(&self.client);
        let mut failed = None;
        let projects = client.projects();
        self.projects_known |= projects.is_ok();
        take(&mut self.projects, projects, &mut failed);
        take(&mut self.tree, client.project_tree(), &mut failed);
        take(&mut self.own_tasks, client.kanban(), &mut failed);
        let board = client.board();
        self.board_known |= !matches!(board, Err(ClientError::Loading));
        take(&mut self.own_board, board, &mut failed);
        take(&mut self.own_inbox, client.inbox(), &mut failed);
        if reads.accounts {
            take(&mut self.accounts, client.accounts(), &mut failed);
        }
        if reads.app {
            take(&mut self.counters, client.counters(), &mut failed);
            take(&mut self.own_visit, client.visit(), &mut failed);
            take(&mut self.own_tries, client.tries(), &mut failed);
        }
        self.tell_namesakes_apart();
        failed
    }

    /// Not an error when it fails: an older service does not say it, and the names are left.
    fn read_origins(&mut self) {
        if let Ok(origins) = self.client.origins() {
            self.origins = origins;
        }
    }

    /// Its projects, to tell which ones another machine has too.
    pub fn known(&self) -> Known<'_> {
        Known {
            projects: &self.projects,
            origins: &self.origins,
            names: &self.names,
        }
    }

    /// The service gives each task the bare name of its project: two "apis" would look the same.
    fn tell_namesakes_apart(&mut self) {
        self.names = namesakes::full_names(&self.projects, &self.tree);
        for task in &mut self.own_tasks {
            if let Some(name) = self.names.get(&task.project) {
                task.project_name.clone_from(name);
            }
        }
        for task in &mut self.own_board {
            let first = task.own_projects.first();
            if let Some(name) = first.and_then(|id| self.names.get(id)) {
                task.project_name = Some(name.clone());
            }
        }
        for decision in &mut self.own_inbox {
            if let Some(name) = self.names.get(&decision.project) {
                decision.project_name.clone_from(name);
            }
        }
    }

    /// Name of a project, with its group when another has the same; its id when it has none.
    pub fn project_name(&self, id: &ProjectId) -> String {
        let name = self.names.get(id).cloned();
        name.unwrap_or_else(|| id.to_string())
    }

    fn visited(&self) -> MachineVisit<'_> {
        let on_board = self.own_board.iter().map(|task| &task.id);
        MachineVisit {
            visit: self.own_visit.as_ref(),
            tasks: on_board
                .chain(self.own_tasks.iter().map(|t| &t.id))
                .collect(),
        }
    }

    /// How many of its tasks are not closed.
    pub fn open_tasks(&self) -> usize {
        self.own_tasks.len()
    }
}

/// Another machine: its link and what it said.
pub struct Away {
    pub machine: Arc<Machine>,
    /// Its link at the last pump.
    pub view: LinkView,
    pub side: Side,
    events: Receiver<ServiceEvent>,
}

impl Away {
    fn new(machine: Arc<Machine>, reads: Reads) -> Self {
        let mut side = Side::new(Arc::clone(&machine.link.client));
        // The window opens again while the machine is silent: what it last said is still known.
        side.refresh(reads);
        side.read_origins();
        Self {
            view: machine.link.view(),
            side,
            events: machine.link.events(),
            machine,
        }
    }

    /// The same machine for another window.
    fn beside(&self) -> Self {
        Self {
            machine: Arc::clone(&self.machine),
            view: self.view.clone(),
            side: self.side.beside(),
            events: self.machine.link.events(),
        }
    }

    pub fn id(&self) -> &MachineId {
        &self.machine.profile.id
    }

    pub fn name(&self) -> &str {
        &self.machine.profile.name
    }

    /// Whether what is shown of it is what it is now.
    pub fn is_ready(&self) -> bool {
        self.view.is_ready()
    }
}

/// What the other machines sent since the last pump.
#[derive(Default)]
pub struct News {
    pub logs: Vec<(honeypot_core::ExecutionId, LogEntry)>,
    /// The lists must be read again.
    pub changed: bool,
    /// Something drawn is another one: an image that arrived.
    pub dirty: bool,
}

pub struct Store {
    /// Changes when the merged lists or their machine assignments change.
    pub board_revision: u64,
    /// The window shows this task only: what is of no use to it is not read.
    only: Option<TaskId>,
    /// In such a window: the page shows what is left of the accounts now.
    pub needs_accounts: bool,
    home: Side,
    pub away: Vec<Away>,
    /// The machine of each task that is not on this computer. A task does not move.
    homes: HashMap<TaskId, MachineId>,
    /// The same for what waits for the human: not everything there belongs to a task.
    askers: HashMap<RequestId, MachineId>,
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
    /// This computer's service fell silent after it answered: the lists are what it last said.
    /// Read it through [`Store::known`].
    pub outage: Option<Outage>,
    /// When it last answered.
    heard: Timestamp,
    /// Since when it reads.
    pub since: Instant,
    /// The concierge (spec §17); `None` when this service has none.
    pub concierge: Option<honeypot_client::concierge::ConciergeView>,
    /// Since when things are new, each task by the mark of its own machine; `None` when no
    /// machine keeps a mark.
    pub visit: Option<Visit>,
    /// What only the human can try, in the tasks of every machine.
    pub tries: Vec<OpenTry>,
    /// The pages opened since the app started: the service may not have said so yet.
    opened: HashMap<TaskId, Timestamp>,
    /// The alerts the human just hid, before the service is told.
    pub leaving: Vec<RequestId>,
}

/// This computer.
impl Deref for Store {
    type Target = Side;

    fn deref(&self) -> &Side {
        &self.home
    }
}

impl DerefMut for Store {
    fn deref_mut(&mut self) -> &mut Side {
        &mut self.home
    }
}

impl Store {
    pub fn new(client: Arc<dyn ServiceClient>) -> Self {
        let mut store = Self::with(Side::new(client), None);
        store.refresh();
        store
    }

    /// The store of a window that shows this task only. It has the clients of this one, and
    /// listens to the machine of the task, not to the others.
    pub fn beside(&self, task: &TaskId) -> Self {
        let mut store = Self::with(self.home.beside(), Some(task.clone()));
        if let Some(away) = self.place(task) {
            store.homes.insert(task.clone(), away.id().clone());
            store.away.push(away.beside());
        }
        store.connection.clone_from(&self.connection);
        store.outage.clone_from(&self.outage);
        store.heard = self.heard;
        store.put_together();
        store
    }

    /// The store of another window that shows the tasks of every machine, with the clients of this
    /// one.
    pub fn beside_whole(&self) -> Self {
        let mut store = Self::with(self.home.beside(), None);
        store.away = self.away.iter().map(Away::beside).collect();
        store.connection.clone_from(&self.connection);
        store.outage.clone_from(&self.outage);
        store.heard = self.heard;
        store.put_together();
        store
    }

    fn with(home: Side, only: Option<TaskId>) -> Self {
        Self {
            home,
            only,
            needs_accounts: false,
            away: vec![],
            board_revision: 0,
            homes: HashMap::new(),
            askers: HashMap::new(),
            tasks: vec![],
            board: vec![],
            inbox: vec![],
            deleted: HashSet::new(),
            error: None,
            read_error: None,
            detail_open: None,
            connection: None,
            outage: None,
            heard: Timestamp::now(),
            since: Instant::now(),
            concierge: None,
            visit: None,
            tries: vec![],
            opened: HashMap::new(),
            leaving: Vec::new(),
        }
    }

    /// What is known, with another service behind it.
    #[cfg(test)]
    pub fn asking(mut self, client: Arc<dyn ServiceClient>) -> Self {
        self.home.client = client;
        self
    }

    /// What to read of this machine; `None`: this computer.
    fn reads(&self, machine: Option<&MachineId>) -> Reads {
        let Some(task) = &self.only else {
            return Reads {
                app: true,
                accounts: true,
            };
        };
        Reads {
            app: false,
            accounts: self.needs_accounts && self.homes.get(task) == machine,
        }
    }

    /// Reads everything the shell shows again. Errors are for the banner, the old data stays.
    pub fn refresh(&mut self) {
        let mut failed = self.home.refresh(self.reads(None));
        if self.only.is_none() {
            let concierge = self.home.client.concierge();
            take(&mut self.concierge, concierge, &mut failed);
        }
        self.follow_the_list();
        if !self.away.is_empty() {
            self.home.read_origins();
        }
        let reads = self.reads(self.away.first().map(Away::id));
        for away in &mut self.away {
            // A silent machine keeps what it last said; its band says so.
            if !away.view.is_ready() {
                continue;
            }
            away.side.read_origins();
            match away.side.refresh(reads) {
                None | Some(ClientError::Unavailable(_) | ClientError::Unauthorized) => {}
                Some(error) => failed = failed.or(Some(error)),
            }
        }
        // The band of the silence says it once for all.
        self.read_error = failed.filter(|_| self.outage.is_none()).map(Problem::from);
        self.put_together();
    }

    /// Machines come, go and take another name on their page.
    fn follow_the_list(&mut self) {
        let mut before = std::mem::take(&mut self.away);
        let place = self.only.as_ref().map(|task| self.homes.get(task));
        for machine in machines::all() {
            // The machines that do not have the task of the window are not read.
            if place.is_some_and(|place| place != Some(&machine.profile.id)) {
                continue;
            }
            let known = before
                .iter()
                .position(|away| Arc::ptr_eq(&away.machine.link, &machine.link));
            self.away.push(match known {
                Some(at) => Away {
                    machine,
                    ..before.swap_remove(at)
                },
                None => {
                    let reads = self.reads(Some(&machine.profile.id));
                    Away::new(machine, reads)
                }
            });
        }
    }

    fn put_together(&mut self) {
        self.tasks.clone_from(&self.home.own_tasks);
        self.board.clone_from(&self.home.own_board);
        self.inbox.clone_from(&self.home.own_inbox);
        self.tries.clone_from(&self.home.own_tries);
        for away in &self.away {
            let side = &away.side;
            self.tries.extend_from_slice(&side.own_tries);
            let ids = side.own_board.iter().map(|t| &t.id);
            for id in ids.chain(side.own_tasks.iter().map(|t| &t.id)) {
                self.homes.insert(id.clone(), away.id().clone());
            }
            for asked in &side.own_inbox {
                self.askers.insert(asked.id.clone(), away.id().clone());
            }
            self.tasks.extend_from_slice(&side.own_tasks);
            self.board.extend_from_slice(&side.own_board);
            self.inbox.extend_from_slice(&side.own_inbox);
        }
        let away = self.away.iter().map(|away| away.side.visited());
        let machines: Vec<_> = [self.home.visited()].into_iter().chain(away).collect();
        self.visit = visits::together(&machines);
        self.keep_opened();
        self.hide_deleted();
    }

    /// When the human last came, for the band: with the name of each machine once several keep
    /// a mark.
    pub fn last_visit(&self) -> Option<String> {
        let mark = |name: String, side: &Side| Some((name, side.own_visit.as_ref()?.mark));
        let home = mark(tr("ui.machines.this").to_string(), &self.home);
        let away = self.away.iter();
        let away = away.filter_map(|away| mark(away.name().to_owned(), &away.side));
        let marks: Vec<_> = home.into_iter().chain(away).collect();
        visits::words(&marks, self.scene().now)
    }

    /// Every machine that answers now, to tell all of them the same; `None`: this computer.
    pub fn answering(&self) -> Vec<(Option<MachineId>, Arc<dyn ServiceClient>)> {
        let away = self.away.iter().filter(|away| away.is_ready());
        let away = away.map(|away| (Some(away.id().clone()), Arc::clone(&away.side.client)));
        let home = (None, Arc::clone(&self.home.client));
        [home].into_iter().chain(away).collect()
    }

    /// Listens to the other machines.
    pub fn hear(&mut self) -> News {
        let mut news = News::default();
        for away in &mut self.away {
            while let Ok(event) = away.events.try_recv() {
                match event {
                    ServiceEvent::Log { execution, entry } => news.logs.push((execution, entry)),
                    ServiceEvent::Changed | ServiceEvent::Touched(_) | ServiceEvent::Ready => {
                        news.changed = true
                    }
                    // The link says whether the machine answers.
                    ServiceEvent::Connected | ServiceEvent::Disconnected(_) => {}
                }
            }
            let view = away.machine.link.view();
            news.changed |= view.state != away.view.state;
            away.view = view;
            news.dirty |= away.side.thumbs.take_arrived();
        }
        news.dirty |= self.home.thumbs.take_arrived();
        news
    }

    /// The machine of this task; `None`: this computer.
    pub fn place(&self, task: &TaskId) -> Option<&Away> {
        let machine = self.homes.get(task)?;
        self.machine(machine)
    }

    /// The machine that asks this; `None`: this computer.
    pub fn asker(&self, request: &RequestId) -> Option<&Away> {
        let machine = self.askers.get(request)?;
        self.machine(machine)
    }

    pub fn machine(&self, id: &MachineId) -> Option<&Away> {
        self.away.iter().find(|away| away.id() == id)
    }

    /// A machine left the app: its tasks belong to nobody here.
    pub fn forget_machine(&mut self, id: &MachineId) {
        self.board_revision += 1;
        self.homes.retain(|_, machine| machine != id);
        self.askers.retain(|_, machine| machine != id);
    }

    /// The machine of this task, and what it said.
    pub fn at(&self, task: &TaskId) -> &Side {
        self.place(task).map_or(&self.home, |away| &away.side)
    }

    /// A machine and what it said; `None`: this computer.
    pub fn side(&self, machine: Option<&MachineId>) -> &Side {
        machine
            .and_then(|id| self.machine(id))
            .map_or(&self.home, |away| &away.side)
    }

    /// The machine of a task that does not answer now: nothing can be asked of it.
    pub fn silent_place(&self, task: &TaskId) -> Option<&Away> {
        self.place(task).filter(|away| !away.is_ready())
    }

    /// Whether the files of this task are on this computer.
    pub fn is_here(&self, task: &TaskId) -> bool {
        self.place(task).is_none()
    }

    /// A task was just made there: its machine is known before the lists are read again.
    pub fn settle(&mut self, task: &TaskId, machine: Option<&MachineId>) {
        if let Some(machine) = machine {
            self.board_revision += 1;
            self.homes.insert(task.clone(), machine.clone());
        }
    }

    /// A task was just deleted: it leaves the lists at once, and for good.
    pub fn forget_task(&mut self, task: &TaskId) {
        self.deleted.insert(task.clone());
        self.hide_deleted();
    }

    /// The page of this task is on screen: nothing older is new in it.
    pub fn opened(&mut self, task: &TaskId) {
        self.opened.insert(task.clone(), Timestamp::now());
        self.keep_opened();
    }

    fn keep_opened(&mut self) {
        let Some(visit) = &mut self.visit else { return };
        for (task, at) in &self.opened {
            let known = visit.opened.entry(task.clone()).or_insert(*at);
            *known = (*known).max(*at);
        }
    }

    /// The service of this computer answers.
    pub fn heard(&mut self) {
        self.heard = Timestamp::now();
    }

    pub fn last_heard(&self) -> Timestamp {
        self.heard
    }

    /// The tasks are still on their way: an empty board says nothing yet.
    pub fn board_on_its_way(&self) -> bool {
        self.board.is_empty() && !self.home.board_known
    }

    /// There is something to show without the service.
    pub fn knows_tasks(&self) -> bool {
        self.home.projects_known && !self.board.is_empty()
    }

    /// The service of this computer no longer answers: from when what is shown is. Nothing can
    /// be written then, and nothing turns.
    pub fn last_known(&self) -> Option<KnownState> {
        self.outage.as_ref()?.known(Instant::now())
    }

    /// The same for one task: another machine still answers for its own.
    pub fn cut_for(&self, task: &TaskId) -> Option<KnownState> {
        self.last_known().filter(|_| self.is_here(task))
    }

    /// Nobody would take an answer or a message for this task now.
    pub fn is_quiet(&self, task: &TaskId) -> bool {
        self.silent_place(task).is_some() || self.cut_for(task).is_some()
    }

    /// The tasks as the screens tell them. Without the service, the ages stop with what is known.
    pub fn scene(&self) -> Scene<'_> {
        Scene {
            tasks: &self.board,
            cards: &self.tasks,
            inbox: &self.inbox,
            now: self
                .last_known()
                .map_or_else(Timestamp::now, |known| known.at),
        }
    }

    fn hide_deleted(&mut self) {
        self.board_revision += 1;
        let deleted = &self.deleted;
        // Gone from the service too: nothing to hide any more.
        let inbox = &self.inbox;
        self.leaving.retain(|id| inbox.iter().any(|d| d.id == *id));
        let leaving = &self.leaving;
        self.inbox.retain(|d| !leaving.contains(&d.id));
        self.tasks.retain(|t| !deleted.contains(&t.id));
        self.board.retain(|t| !deleted.contains(&t.id));
        self.inbox.retain(|d| !deleted.contains(&d.task));
    }

    /// Why this machine did not do what it was asked. `None`: the answer never came.
    pub fn refusal(&self, error: ClientError, machine: Option<&MachineId>) -> Option<Problem> {
        match (error, machine.and_then(|id| self.machine(id))) {
            (ClientError::Loading, _) => None,
            (error @ ClientError::Unavailable(_), Some(away)) => Some(Problem {
                text: trf("ui.machines.not_sent", &[("name", away.name().to_owned())]).into(),
                detail: error.detail(),
            }),
            (error, _) => Some(error.into()),
        }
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

    pub fn task(&self, id: &TaskId) -> Option<&TaskCard> {
        self.tasks.iter().find(|t| &t.id == id)
    }

    pub fn board_task(&self, id: &TaskId) -> Option<&BoardTask> {
        self.board.iter().find(|t| &t.id == id)
    }
}

#[cfg(test)]
pub mod tests;
