//! A [`ServiceClient`] that never blocks the UI thread on reads.
//!
//! Reads answer from a snapshot. A missing entry answers [`ClientError::Loading`] and is fetched
//! by a small pool of worker threads; a stale entry (older than [`TTL`], or older than the last
//! service event) answers its old value and is fetched again. When a fetch brings a different
//! value, subscribers receive [`ServiceEvent::Changed`] and the screens read again. While the
//! service cannot be reached, what was read last stays: the screens say from when it is.
//!
//! Writes go straight to the wrapped client (they block: the shell runs them off the UI thread),
//! then invalidate the snapshot.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use honeypot_core::code::{CodeAnswer, CodeHereQuestion, CodeQuestion, ProjectOrigins};
use honeypot_core::{ChatId, ExecutionId, ProjectId, RequestId, TaskId};

use super::*;
mod now;

/// How long a value is shown without being fetched again (events refresh it sooner).
pub const TTL: Duration = Duration::from_secs(5);
const WORKERS: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Key {
    Projects,
    Accounts,
    Groups,
    Counters,
    Kanban,
    ClosedTasks,
    Inbox,
    Concierge,
    Execution(TaskId),
    Log(ExecutionId),
    Diff(ExecutionId),
    Review(TaskId),
    Orchestrations,
    OrchestrationsIn(Option<ProjectId>),
    Agents(Option<ProjectId>),
    Settings(ProjectId),
    Chats(ProjectId),
    Chat(ChatId),
    Sessions(ExecutionId),
    Transcript(ExecutionId, String),
    TaskInfo(TaskId),
    ExecutionById(TaskId, ExecutionId),
    Quotas,
    LaunchPreview(LaunchQuestion),
    Code(CodeQuestion),
    CodeHere(CodeHereQuestion),
    Origins,
    TaskAttachments(ProjectId, TaskId),
    Board,
    Visit,
    Logbook(TaskId),
    BoardTask(TaskId),
    Thread(TaskId),
    TaskAgents(TaskId),
    Documents(TaskId),
    Document(TaskId, String),
    Notes(TaskId),
    Results(results::ResultsKey),
    Points(points::PointsKey),
    AgentReview(agent_review::ReviewKey),
    Team(team::TeamKey),
    Places(TaskId),
    Folder(TaskId, String, String),
    FoundFiles(TaskId, String),
    File(TaskId, String, String),
    FileDiff(TaskId, String, String),
    SignIn(String),
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Value {
    Projects(Vec<ProjectSummary>),
    Accounts(Box<honeypot_core::accounts::AccountsView>),
    Groups(honeypot_core::ProjectTree),
    Counters(Counters),
    Kanban(Vec<TaskCard>),
    ClosedTasks(Vec<ClosedTask>),
    Inbox(Vec<Decision>),
    Concierge(Option<Box<concierge::ConciergeView>>),
    Execution(Option<Box<ExecutionView>>),
    Log(Vec<LogEntry>),
    Diff(DiffData),
    Review(Box<ReviewView>),
    Orchestrations(Vec<OrchestrationSummary>),
    Agents(Vec<AgentDetail>),
    Settings(Box<ProjectSettings>),
    Chats(Vec<ChatSummary>),
    Chat(Box<ChatDetail>),
    Sessions(Vec<AgentSession>),
    Transcript(Box<AgentTranscript>),
    TaskInfo(Box<TaskInfo>),
    Quotas(Vec<QuotaState>),
    LaunchPreview(Box<LaunchPreview>),
    Code(CodeAnswer),
    Origins(Vec<ProjectOrigins>),
    TaskAttachments(Vec<TaskAttachment>),
    Board(Vec<board::BoardTask>),
    Visit(Option<honeypot_core::Visit>),
    Logbook(Box<Logbook>),
    BoardTask(Box<board::BoardTask>),
    Thread(Box<board::TaskThread>),
    TaskAgents(Vec<board::RunAgents>),
    Documents(Vec<board::DocumentSummary>),
    Document(Box<board::DocumentDetail>),
    Notes(Vec<board::TaskNote>),
    Results(results::ResultsValue),
    Points(points::PointsValue),
    AgentReview(agent_review::ReviewValue),
    Team(team::TeamValue),
    Places(Vec<TaskPlace>),
    Folder(Vec<FolderEntry>),
    FoundFiles(Vec<FoundFile>),
    File(FileContent),
    SignIn(SignInStatus),
}

fn fetch(client: &dyn ServiceClient, key: &Key) -> ClientResult<Value> {
    Ok(match key {
        Key::Projects => Value::Projects(client.projects()?),
        Key::Accounts => Value::Accounts(Box::new(client.accounts()?)),
        Key::Groups => Value::Groups(client.project_tree()?),
        Key::Counters => Value::Counters(client.counters()?),
        Key::Kanban => Value::Kanban(client.kanban()?),
        Key::ClosedTasks => Value::ClosedTasks(client.closed_tasks()?),
        Key::Inbox => Value::Inbox(client.inbox()?),
        Key::Concierge => Value::Concierge(client.concierge()?.map(Box::new)),
        Key::Execution(task) => Value::Execution(client.execution(task)?.map(Box::new)),
        Key::Log(execution) => Value::Log(client.log(execution)?),
        Key::Diff(execution) => Value::Diff(client.diff(execution)?),
        Key::Review(task) => Value::Review(Box::new(client.review(task)?)),
        Key::Orchestrations => Value::Orchestrations(client.orchestrations()?),
        Key::OrchestrationsIn(project) => {
            Value::Orchestrations(client.orchestrations_in(project.as_ref())?)
        }
        Key::Agents(project) => Value::Agents(client.agents(project.as_ref())?),
        Key::Settings(project) => Value::Settings(Box::new(client.project_settings(project)?)),
        Key::Chats(project) => Value::Chats(client.chats(project)?),
        Key::Chat(chat) => Value::Chat(Box::new(client.chat(chat)?)),
        Key::Sessions(execution) => Value::Sessions(client.sessions(execution)?),
        Key::Transcript(execution, agent) => {
            Value::Transcript(Box::new(client.transcript(execution, agent)?))
        }
        Key::TaskInfo(task) => Value::TaskInfo(Box::new(client.task_info(task)?)),
        Key::ExecutionById(task, execution) => {
            Value::Execution(Some(Box::new(client.execution_by_id(task, execution)?)))
        }
        Key::Quotas => Value::Quotas(client.quotas()?),
        Key::LaunchPreview(question) => {
            Value::LaunchPreview(Box::new(client.launch_preview(question)?))
        }
        Key::Code(question) => Value::Code(client.code(question)?),
        Key::CodeHere(question) => Value::Code(client.code_here(question)?),
        Key::Origins => Value::Origins(client.origins()?),
        Key::TaskAttachments(project, task) => {
            Value::TaskAttachments(client.task_attachments(project, task)?)
        }
        Key::Board => Value::Board(client.board()?),
        Key::Visit => Value::Visit(client.visit()?),
        Key::Logbook(task) => Value::Logbook(Box::new(client.logbook(task)?)),
        Key::BoardTask(task) => Value::BoardTask(Box::new(client.board_task(task)?)),
        Key::Thread(task) => Value::Thread(Box::new(client.thread(task)?)),
        Key::TaskAgents(task) => Value::TaskAgents(client.task_agents(task)?),
        Key::Documents(task) => Value::Documents(client.documents(task)?),
        Key::Document(task, name) => Value::Document(Box::new(client.document(task, name)?)),
        Key::Notes(task) => Value::Notes(client.notes(task)?),
        Key::Results(key) => Value::Results(results::fetch(client, key)?),
        Key::Points(key) => Value::Points(points::fetch(client, key)?),
        Key::AgentReview(key) => Value::AgentReview(agent_review::fetch(client, key)?),
        Key::Team(key) => Value::Team(team::fetch(client, key)?),
        Key::Places(task) => Value::Places(client.places(task)?),
        Key::Folder(task, place, path) => Value::Folder(client.folder(task, place, path)?),
        Key::FoundFiles(task, query) => Value::FoundFiles(client.find_files(task, query)?),
        Key::File(task, place, path) => Value::File(client.file(task, place, path)?),
        Key::FileDiff(task, place, path) => Value::Diff(client.file_diff(task, place, path)?),
        Key::SignIn(harness) => Value::SignIn(client.sign_in(harness)?),
    })
}

struct Entry {
    /// Generation of the snapshot when the fetch started.
    generation: u64,
    fetched: Instant,
    value: ClientResult<Value>,
}

#[derive(Default)]
struct State {
    /// Bumped by every service event and every write: older entries are stale.
    generation: u64,
    entries: HashMap<Key, Entry>,
    queued: HashSet<Key>,
    queue: VecDeque<Key>,
    stop: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    work: Condvar,
    subscribers: Mutex<Vec<Sender<ServiceEvent>>>,
    /// What was never read is still on its way, not an error ([`CachedClient::keeping`]).
    keeps: bool,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn broadcast(&self, event: ServiceEvent) {
        let mut subscribers = self.subscribers.lock().unwrap_or_else(|p| p.into_inner());
        subscribers.retain(|tx| tx.send(event.clone()).is_ok());
    }

    fn invalidate(&self) {
        self.state().generation += 1;
    }
}

pub struct CachedClient {
    inner: Arc<dyn ServiceClient>,
    shared: Arc<Shared>,
}

impl CachedClient {
    pub fn new(inner: Arc<dyn ServiceClient>) -> Self {
        Self::with(inner, false)
    }

    /// The cache of another machine: while it does not answer, what was read last stays, and what
    /// was never read is still on its way. The screens say once that the machine is silent.
    pub fn keeping(inner: Arc<dyn ServiceClient>) -> Self {
        Self::with(inner, true)
    }

    /// Reads everything again: the service may have changed while nobody listened.
    pub fn read_again(&self) {
        self.shared.invalidate();
        self.shared.broadcast(ServiceEvent::Changed);
    }

    fn with(inner: Arc<dyn ServiceClient>, keeps: bool) -> Self {
        let shared = Arc::new(Shared {
            keeps,
            ..Shared::default()
        });
        for index in 0..WORKERS {
            let shared = Arc::clone(&shared);
            let inner = Arc::clone(&inner);
            thread::Builder::new()
                .name(format!("honeypot-fetch-{index}"))
                .spawn(move || work(&shared, inner.as_ref()))
                .expect("fetch thread");
        }
        // Service events: invalidate, then tell the screens.
        let events = inner.subscribe();
        let pump = Arc::clone(&shared);
        thread::Builder::new()
            .name("honeypot-events".into())
            .spawn(move || {
                while let Ok(event) = events.recv() {
                    if pump.state().stop {
                        return;
                    }
                    match event {
                        ServiceEvent::Disconnected(_) => pump.broadcast(event),
                        other => {
                            pump.invalidate();
                            pump.broadcast(other);
                        }
                    }
                }
            })
            .expect("event thread");
        Self { inner, shared }
    }

    /// The client the cache reads from (for the calls that go straight through).
    pub(super) fn inner(&self) -> &dyn ServiceClient {
        self.inner.as_ref()
    }

    pub(super) fn read<T>(
        &self,
        key: Key,
        pick: impl FnOnce(&Value) -> Option<T>,
    ) -> ClientResult<T> {
        let mut state = self.shared.state();
        let generation = state.generation;
        let (answer, fresh) = match state.entries.get(&key) {
            None => (Err(ClientError::Loading), false),
            Some(entry) => {
                let fresh = entry.generation >= generation && entry.fetched.elapsed() < TTL;
                let answer = match &entry.value {
                    Ok(value) => pick(value).ok_or(ClientError::Loading),
                    Err(error) => Err(error.clone()),
                };
                (answer, fresh)
            }
        };
        if !fresh && state.queued.insert(key.clone()) {
            state.queue.push_back(key);
            self.shared.work.notify_one();
        }
        answer
    }

    /// A write went through: everything may have changed.
    pub(super) fn wrote<T>(&self, result: ClientResult<T>) -> ClientResult<T> {
        if result.is_ok() {
            self.shared.invalidate();
            self.shared.broadcast(ServiceEvent::Changed);
        }
        result
    }

    /// A write that changed one value only: the rest of the snapshot stays fresh.
    pub(super) fn wrote_only<T>(&self, key: Key, result: ClientResult<T>) -> ClientResult<T> {
        if result.is_ok() {
            let mut state = self.shared.state();
            if state.queued.insert(key.clone()) {
                state.queue.push_back(key);
                self.shared.work.notify_one();
            }
        }
        result
    }
}

/// Root folder files are read when a screen opens them, never cached: the editor must see what
/// is on disk. Writes go through and invalidate the cache like the other writes.
impl config::ConfigClient for CachedClient {
    fn project_config(&self, project: &ProjectId) -> ClientResult<config::ProjectConfigFile> {
        self.inner.project_config(project)
    }
    fn create_project(
        &self,
        id: Option<&str>,
        draft: &config::ProjectConfigDraft,
    ) -> ClientResult<config::WriteOutcome<ProjectId>> {
        self.wrote(self.inner.create_project(id, draft))
    }
    fn save_project_config(
        &self,
        project: &ProjectId,
        hash: &str,
        draft: &config::ProjectConfigDraft,
    ) -> ClientResult<config::WriteOutcome<config::Saved>> {
        self.wrote(self.inner.save_project_config(project, hash, draft))
    }
    fn save_project_text(
        &self,
        project: &ProjectId,
        hash: &str,
        text: &str,
    ) -> ClientResult<config::WriteOutcome<config::Saved>> {
        self.wrote(self.inner.save_project_text(project, hash, text))
    }
    fn save_project_prompt(
        &self,
        project: &ProjectId,
        hash: Option<&str>,
        text: &str,
    ) -> ClientResult<config::WriteOutcome<config::Saved>> {
        self.wrote(self.inner.save_project_prompt(project, hash, text))
    }
    fn delete_project(&self, project: &ProjectId, files: bool) -> ClientResult<()> {
        self.wrote(self.inner.delete_project(project, files))
    }
    fn repos_status(&self, project: &ProjectId) -> ClientResult<Vec<config::RepoStatus>> {
        self.inner.repos_status(project)
    }
    fn learned_permissions(&self, project: &ProjectId) -> ClientResult<config::LearnedPermissions> {
        self.inner.learned_permissions(project)
    }
    fn revoke_learned(
        &self,
        project: &ProjectId,
        rule: &config::RevokeRule,
    ) -> ClientResult<config::WriteOutcome<config::Saved>> {
        self.wrote(self.inner.revoke_learned(project, rule))
    }
    fn agent_file(
        &self,
        name: &str,
        project: Option<&ProjectId>,
    ) -> ClientResult<config::AgentFile> {
        self.inner.agent_file(name, project)
    }
    fn create_agent(
        &self,
        project: Option<&ProjectId>,
        source: &config::NewAgentSource,
    ) -> ClientResult<config::WriteOutcome<config::Saved>> {
        self.wrote(self.inner.create_agent(project, source))
    }
    fn save_agent(
        &self,
        name: &str,
        project: Option<&ProjectId>,
        hash: &str,
        definition: &config::AgentDraft,
    ) -> ClientResult<config::WriteOutcome<config::Saved>> {
        self.wrote(self.inner.save_agent(name, project, hash, definition))
    }
    fn delete_agent(
        &self,
        name: &str,
        project: Option<&ProjectId>,
        force: bool,
    ) -> ClientResult<config::DeleteOutcome> {
        self.wrote(self.inner.delete_agent(name, project, force))
    }
    fn orchestration_file(
        &self,
        name: &str,
        project: Option<&ProjectId>,
    ) -> ClientResult<config::OrchestrationFile> {
        self.inner.orchestration_file(name, project)
    }
    fn create_orchestration(
        &self,
        project: Option<&ProjectId>,
        source: &config::NewOrchestrationSource,
    ) -> ClientResult<config::WriteOutcome<config::Saved>> {
        self.wrote(self.inner.create_orchestration(project, source))
    }
    fn save_orchestration(
        &self,
        name: &str,
        project: Option<&ProjectId>,
        hash: &str,
        text: &str,
    ) -> ClientResult<config::WriteOutcome<config::Saved>> {
        self.wrote(self.inner.save_orchestration(name, project, hash, text))
    }
    fn validate_orchestration(
        &self,
        project: Option<&ProjectId>,
        name: Option<&str>,
        text: &str,
    ) -> ClientResult<Vec<config::ConfigDiagnostic>> {
        self.inner.validate_orchestration(project, name, text)
    }
    fn delete_orchestration(
        &self,
        name: &str,
        project: Option<&ProjectId>,
        force: bool,
    ) -> ClientResult<config::DeleteOutcome> {
        self.wrote(self.inner.delete_orchestration(name, project, force))
    }
}

impl Drop for CachedClient {
    fn drop(&mut self) {
        self.shared.state().stop = true;
        self.shared.work.notify_all();
    }
}

fn work(shared: &Shared, client: &dyn ServiceClient) {
    loop {
        let (key, generation) = {
            let mut state = shared.state();
            loop {
                if state.stop {
                    return;
                }
                if let Some(key) = state.queue.pop_front() {
                    break (key, state.generation);
                }
                state = shared.work.wait(state).unwrap_or_else(|p| p.into_inner());
            }
        };
        let asked = Instant::now();
        let value = fetch(client, &key);
        let changed = {
            let mut state = shared.state();
            state.queued.remove(&key);
            if state.entries.get(&key).is_some_and(|e| e.fetched > asked) {
                continue;
            }
            let away = matches!(value, Err(ClientError::Unavailable(_)));
            let silent = away || matches!(value, Err(ClientError::Unauthorized));
            // The last visit known says what is new, with or without the service.
            let keeps = shared.keeps || key == Key::Visit;
            let was_read = state.entries.get(&key).is_some_and(|e| e.value.is_ok());
            if keeps && silent || away && was_read {
                if let Some(old) = state.entries.get_mut(&key) {
                    old.fetched = Instant::now();
                    old.generation = generation;
                }
                continue;
            }
            let changed = state.entries.get(&key).is_none_or(|old| old.value != value);
            state.entries.insert(
                key,
                Entry {
                    generation,
                    fetched: Instant::now(),
                    value,
                },
            );
            changed
        };
        if changed {
            shared.broadcast(ServiceEvent::Changed);
        }
    }
}

impl ServiceClient for CachedClient {
    fn projects(&self) -> ClientResult<Vec<ProjectSummary>> {
        self.read(Key::Projects, |v| match v {
            Value::Projects(x) => Some(x.clone()),
            _ => None,
        })
    }

    /// Read on demand, straight from the service (call it off the UI thread).
    fn addable_projects(&self) -> ClientResult<Vec<ProjectId>> {
        self.inner.addable_projects()
    }

    fn add_project(&self, project: &ProjectId) -> ClientResult<()> {
        self.wrote(self.inner.add_project(project))
    }

    fn remove_project(&self, project: &ProjectId) -> ClientResult<()> {
        self.wrote(self.inner.remove_project(project))
    }

    fn counters(&self) -> ClientResult<Counters> {
        self.read(Key::Counters, |v| match v {
            Value::Counters(x) => Some(x.clone()),
            _ => None,
        })
    }

    fn kanban(&self) -> ClientResult<Vec<TaskCard>> {
        self.read(Key::Kanban, |v| match v {
            Value::Kanban(x) => Some(x.clone()),
            _ => None,
        })
    }

    fn closed_tasks(&self) -> ClientResult<Vec<ClosedTask>> {
        self.read(Key::ClosedTasks, |v| match v {
            Value::ClosedTasks(x) => Some(x.clone()),
            _ => None,
        })
    }

    fn close_task(&self, project: &ProjectId, task: &TaskId) -> ClientResult<Vec<ReleasedLine>> {
        self.wrote(self.inner.close_task(project, task))
    }

    fn approve_and_close(
        &self,
        task: &TaskId,
        review: &RequestId,
        seen: Option<String>,
    ) -> ClientResult<Vec<ReleasedLine>> {
        self.wrote(self.inner.approve_and_close(task, review, seen))
    }

    fn reopen_task(&self, project: &ProjectId, task: &TaskId) -> ClientResult<()> {
        self.wrote(self.inner.reopen_task(project, task))
    }

    fn task_fields(&self, task: &TaskId) -> ClientResult<TaskFields> {
        self.inner.task_fields(task)
    }

    fn start_execution(&self, task: &TaskId, options: LaunchOptions) -> ClientResult<ExecutionId> {
        self.wrote(self.inner.start_execution(task, options))
    }

    fn execution(&self, task: &TaskId) -> ClientResult<Option<ExecutionView>> {
        self.read(Key::Execution(task.clone()), |v| match v {
            Value::Execution(x) => Some(x.as_deref().cloned()),
            _ => None,
        })
    }

    fn control(&self, execution: &ExecutionId, action: ControlAction) -> ClientResult<()> {
        self.wrote(self.inner.control(execution, action))
    }

    fn send_message(
        &self,
        execution: &ExecutionId,
        agent: &str,
        message: OutgoingMessage,
    ) -> ClientResult<MessageDelivery> {
        self.wrote(self.inner.send_message(execution, agent, message))
    }

    fn sessions(&self, execution: &ExecutionId) -> ClientResult<Vec<AgentSession>> {
        self.read(Key::Sessions(execution.clone()), |v| match v {
            Value::Sessions(x) => Some(x.clone()),
            _ => None,
        })
    }

    fn transcript(&self, execution: &ExecutionId, agent: &str) -> ClientResult<AgentTranscript> {
        self.read(
            Key::Transcript(execution.clone(), agent.to_owned()),
            |v| match v {
                Value::Transcript(x) => Some(x.as_ref().clone()),
                _ => None,
            },
        )
    }

    fn log(&self, execution: &ExecutionId) -> ClientResult<Vec<LogEntry>> {
        self.read(Key::Log(execution.clone()), |v| match v {
            Value::Log(x) => Some(x.clone()),
            _ => None,
        })
    }

    fn diff(&self, execution: &ExecutionId) -> ClientResult<DiffData> {
        self.read(Key::Diff(execution.clone()), |v| match v {
            Value::Diff(x) => Some(x.clone()),
            _ => None,
        })
    }

    /// Artifacts are read once, on demand: straight to the service (call it off the UI thread).
    fn artifact(&self, execution: &ExecutionId, name: &str) -> ClientResult<String> {
        self.inner.artifact(execution, name)
    }

    fn inbox(&self) -> ClientResult<Vec<Decision>> {
        self.read(Key::Inbox, |v| match v {
            Value::Inbox(x) => Some(x.clone()),
            _ => None,
        })
    }

    fn answer(&self, request: &RequestId, answer: AnswerRequest) -> ClientResult<()> {
        self.wrote(self.inner.answer(request, answer))
    }

    fn dismiss_alert(&self, alert: &RequestId) -> ClientResult<()> {
        self.wrote(self.inner.dismiss_alert(alert))
    }

    fn review(&self, task: &TaskId) -> ClientResult<ReviewView> {
        self.read(Key::Review(task.clone()), |v| match v {
            Value::Review(x) => Some(x.as_ref().clone()),
            _ => None,
        })
    }

    fn orchestrations(&self) -> ClientResult<Vec<OrchestrationSummary>> {
        self.read(Key::Orchestrations, |v| match v {
            Value::Orchestrations(x) => Some(x.clone()),
            _ => None,
        })
    }

    fn orchestrations_in(
        &self,
        project: Option<&ProjectId>,
    ) -> ClientResult<Vec<OrchestrationSummary>> {
        self.read(Key::OrchestrationsIn(project.cloned()), |v| match v {
            Value::Orchestrations(x) => Some(x.clone()),
            _ => None,
        })
    }

    fn agents(&self, project: Option<&ProjectId>) -> ClientResult<Vec<AgentDetail>> {
        self.read(Key::Agents(project.cloned()), |v| match v {
            Value::Agents(x) => Some(x.clone()),
            _ => None,
        })
    }

    fn reload_catalog(&self) -> ClientResult<()> {
        self.wrote(self.inner.reload_catalog())
    }

    // Machine settings: read off the UI thread (settings screen, notifier), never cached.
    fn global_settings(&self) -> ClientResult<GlobalSettings> {
        self.inner.global_settings()
    }

    fn save_global_settings(&self, settings: MachineSettings) -> ClientResult<GlobalSettings> {
        self.inner.save_global_settings(settings)
    }

    fn harness_health(&self) -> ClientResult<Vec<HarnessHealth>> {
        self.inner.harness_health()
    }

    // The concierge: the view is cached (the Board shows it); a write invalidates it, and the
    // service's `concierge_changed` frame (any event) reads it again.
    fn concierge(&self) -> ClientResult<Option<concierge::ConciergeView>> {
        self.read(Key::Concierge, |v| match v {
            Value::Concierge(x) => Some(x.as_deref().cloned()),
            _ => None,
        })
    }

    fn request_digest(&self) -> ClientResult<()> {
        self.wrote(self.inner.request_digest())
    }

    fn create_concierge_agent(
        &self,
        draft: concierge::AgentDraft,
    ) -> ClientResult<concierge::ConciergeWrite> {
        self.wrote(self.inner.create_concierge_agent(draft))
    }

    fn update_concierge_agent(
        &self,
        patch: concierge::AgentPatch,
    ) -> ClientResult<concierge::ConciergeWrite> {
        self.wrote(self.inner.update_concierge_agent(patch))
    }

    fn concierge_settings(&self) -> ClientResult<concierge::ConciergeSettings> {
        self.inner.concierge_settings()
    }

    fn save_concierge_settings(
        &self,
        settings: concierge::ConciergeSettings,
    ) -> ClientResult<concierge::ConciergeSettings> {
        self.wrote(self.inner.save_concierge_settings(settings))
    }

    fn project_settings(&self, project: &ProjectId) -> ClientResult<ProjectSettings> {
        self.read(Key::Settings(project.clone()), |v| match v {
            Value::Settings(x) => Some(x.as_ref().clone()),
            _ => None,
        })
    }

    fn chats(&self, project: &ProjectId) -> ClientResult<Vec<ChatSummary>> {
        self.read(Key::Chats(project.clone()), |v| match v {
            Value::Chats(x) => Some(x.clone()),
            _ => None,
        })
    }

    fn chat(&self, chat: &ChatId) -> ClientResult<ChatDetail> {
        self.read(Key::Chat(chat.clone()), |v| match v {
            Value::Chat(x) => Some(x.as_ref().clone()),
            _ => None,
        })
    }

    fn create_chat(&self, project: &ProjectId, options: NewChat) -> ClientResult<ChatId> {
        self.wrote(self.inner.create_chat(project, options))
    }

    fn stop_chat(&self, chat: &ChatId) -> ClientResult<()> {
        self.wrote(self.inner.stop_chat(chat))
    }

    /// Images do not change and are kept by the screen (`images::ImageStore`): straight through.
    fn attachment(&self, source: &AttachmentSource, file: &str) -> ClientResult<Vec<u8>> {
        self.inner.attachment(source, file)
    }

    fn send_chat(&self, chat: &ChatId, message: OutgoingMessage) -> ClientResult<MessageDelivery> {
        self.wrote(self.inner.send_chat(chat, message))
    }

    fn answer_chat(&self, chat: &ChatId, request: &RequestId, allow: bool) -> ClientResult<()> {
        self.wrote(self.inner.answer_chat(chat, request, allow))
    }

    fn subscribe(&self) -> Receiver<ServiceEvent> {
        let (tx, rx) = channel();
        self.shared
            .subscribers
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push(tx);
        rx
    }
}

#[cfg(test)]
mod tests;
