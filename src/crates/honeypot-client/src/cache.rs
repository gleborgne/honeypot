//! A [`ServiceClient`] that never blocks the UI thread on reads.
//!
//! Reads answer from a snapshot. A missing entry answers [`ClientError::Loading`] and is fetched
//! by a small pool of worker threads; a stale entry (too old, or touched by an event of the
//! service: [`touched`]) answers its old value and is fetched again. When a fetch brings a
//! different value, subscribers receive [`ServiceEvent::Ready`] and the screens read again. While
//! the service cannot be reached, what was read last stays: the screens say from when it is.
//!
//! Writes go straight to the wrapped client (they block: the shell runs them off the UI thread),
//! then invalidate the snapshot.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use honeypot_api::changes::{Change, Topic};
use honeypot_core::code::{CodeAnswer, CodeHereQuestion, CodeQuestion, ProjectOrigins};
use honeypot_core::{ChatId, ExecutionId, ProjectId, RequestId, TaskId};

use super::*;
mod config_files;
mod fetch;
use fetch::fetch;
mod lanes;
mod now;
mod priority;
pub use priority::with_thread_priority;
mod touched;
mod worker;

use lanes::Lane;
use touched::Changes;

/// How long a value is shown without being fetched again while no event of the service arrives:
/// it is silent, or it was never heard. It is also how soon a read that failed is tried again.
pub const TTL: Duration = Duration::from_secs(5);
/// The same while its events arrive: they say what changed. What is left is the ages counted in
/// minutes, and what nobody announces.
const LIVE_TTL: Duration = Duration::from_secs(60);
/// The same for files and Git: an editor or a terminal announces nothing.
const FILES_TTL: Duration = Duration::from_secs(20);
/// Between two Git reads of the folders of a task, however many events arrive.
const PLACES_APART: Duration = Duration::from_secs(2);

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
    ExecutionRecord(TaskId),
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
    Recent(ExecutionId, String, usize),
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
    Tries,
    Logbook(TaskId),
    BoardTask(TaskId),
    Thread(TaskId),
    TaskAgents(TaskId),
    Documents(TaskId),
    Document(TaskId, String),
    Notes(TaskId),
    Results(results::ResultsKey),
    Points(points::PointsKey),
    Sheet(project_sheet::SheetKey),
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
    Transcript(Arc<AgentTranscript>),
    TaskInfo(Box<TaskInfo>),
    Quotas(Vec<QuotaState>),
    LaunchPreview(Box<LaunchPreview>),
    Code(CodeAnswer),
    Origins(Vec<ProjectOrigins>),
    TaskAttachments(Vec<TaskAttachment>),
    Board(Vec<board::BoardTask>),
    Visit(Option<honeypot_core::Visit>),
    Tries(Vec<tries::OpenTry>),
    Logbook(Box<Logbook>),
    BoardTask(Box<board::BoardTask>),
    Thread(Box<board::TaskThread>),
    TaskAgents(Vec<board::RunAgents>),
    Documents(Vec<board::DocumentSummary>),
    Document(Box<board::DocumentDetail>),
    Notes(Vec<board::TaskNote>),
    Results(results::ResultsValue),
    Points(points::PointsValue),
    Sheet(project_sheet::SheetValue),
    AgentReview(agent_review::ReviewValue),
    Team(team::TeamValue),
    Places(Vec<TaskPlace>),
    Folder(Vec<FolderEntry>),
    FoundFiles(Vec<FoundFile>),
    File(FileContent),
    SignIn(SignInStatus),
}

struct Entry {
    /// Generation of the snapshot when the fetch started.
    generation: u64,
    /// An event touched it since.
    stale: bool,
    /// Which read brought it: [`State::asks`] when it started. One that started before never
    /// takes its place, whichever ends first.
    asked: u64,
    /// For its age only.
    fetched: Instant,
    used: Instant,
    value: Arc<ClientResult<Value>>,
}

#[derive(Default)]
struct State {
    /// Explicit writes and reconnects bypass the short Git polling interval.
    places_generation: u64,
    /// Bumped by what may have changed everything: a write, a new connection. Older entries are
    /// stale.
    generation: u64,
    /// Bumped with it, and by what touches the lists of the Board: see [`BoardReads`].
    lists: u64,
    /// The last events that say what they touch.
    changes: Changes,
    /// The events of the service arrive.
    live: bool,
    /// The reads started so far.
    asked: u64,
    entries: HashMap<Key, Entry>,
    trim_pending: bool,
    queued: HashSet<Key>,
    queue: VecDeque<Key>,
    timed: HashMap<Key, (u64, Instant)>,
    /// Written while a worker was reading it: what that worker brings may be from before.
    written: HashSet<Key>,
    stop: bool,
}

#[derive(Default)]
struct Shared {
    /// Worker-only lock, never held over a network call.
    board_reads: Mutex<Option<(u64, Instant, Arc<BoardReads>)>>,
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
        drop(subscribers);
        bell::ring();
    }

    fn invalidate(&self) {
        let mut state = self.state();
        state.generation += 1;
        state.lists += 1;
        state.places_generation = state.generation;
    }

    /// What an event of the service makes of the snapshot.
    fn hear(&self, event: &ServiceEvent) {
        match event {
            ServiceEvent::Connected => {
                self.invalidate();
                self.state().live = true;
            }
            ServiceEvent::Disconnected(_) => self.state().live = false,
            ServiceEvent::Touched(change) if !change.is_everything() => {
                self.state().touch(change.clone());
            }
            ServiceEvent::Changed | ServiceEvent::Touched(_) => {
                let mut state = self.state();
                state.generation += 1;
                state.lists += 1;
            }
            ServiceEvent::Log { .. } | ServiceEvent::Ready => {}
        }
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
        for (index, lane) in lanes::ALL.into_iter().enumerate() {
            let shared = Arc::clone(&shared);
            let inner = Arc::clone(&inner);
            thread::Builder::new()
                .name(format!("honeypot-fetch-{index}"))
                .spawn(move || worker::work(&shared, inner.as_ref(), lane))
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
                    pump.hear(&event);
                    pump.broadcast(event);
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
        let (generation, places_generation) = (state.generation, state.places_generation);
        let live = state.live;
        let entry = state.entries.get_mut(&key).map(|entry| {
            entry.used = Instant::now();
            &*entry
        });
        let snapshot = entry.map(|e| Arc::clone(&e.value));
        let fresh = entry.is_some_and(|e| {
            let age = e.fetched.elapsed();
            // The thread also needs paths with its drawers closed. A burst of agent
            // events should not launch Git processes for every frame of that thread.
            let recent_places = matches!(key, Key::Places(_))
                && e.value.is_ok()
                && e.generation >= places_generation
                && age < PLACES_APART;
            let lasts = match (live && e.value.is_ok(), Lane::of(&key)) {
                (false, _) => TTL,
                (true, Lane::Files) => FILES_TTL,
                (true, Lane::Talks | Lane::Rest) => LIVE_TTL,
            };
            recent_places || (!e.stale && e.generation >= generation && age < lasts)
        });
        if !fresh {
            let new = state.queued.insert(key.clone());
            state.schedule(key, new);
            if new {
                // Only one woken could be the one that leaves this read to the others.
                self.shared.work.notify_all();
            }
        }
        // Large transcripts and diffs must not block readers of unrelated keys.
        drop(state);
        match snapshot.as_deref() {
            Some(Ok(value)) => pick(value).ok_or(ClientError::Loading),
            Some(Err(error)) => Err(error.clone()),
            None => Err(ClientError::Loading),
        }
    }

    /// A write went through: everything may have changed.
    pub(super) fn wrote<T>(&self, result: ClientResult<T>) -> ClientResult<T> {
        if result.is_ok() {
            self.shared.invalidate();
            self.shared.broadcast(ServiceEvent::Changed);
        }
        result
    }

    /// A write of which one knows all it changes: the rest of the snapshot stays fresh.
    pub(super) fn wrote_in<T>(&self, change: Change, result: ClientResult<T>) -> ClientResult<T> {
        if result.is_ok() {
            self.shared.state().touch(change.clone());
            self.shared.broadcast(ServiceEvent::Touched(change));
        }
        result
    }

    /// A write to one task, of which one knows what it changes there.
    pub(super) fn wrote_task<T>(
        &self,
        task: &TaskId,
        topics: &[Topic],
        result: ClientResult<T>,
    ) -> ClientResult<T> {
        self.wrote_in(Change::in_task(task.clone(), topics), result)
    }

    /// A write that changed one value only: the rest of the snapshot stays fresh.
    pub(super) fn wrote_only<T>(&self, key: Key, result: ClientResult<T>) -> ClientResult<T> {
        if result.is_ok() {
            self.shared.state().read_again(key);
            self.shared.work.notify_all();
        }
        result
    }
}

/// Root folder files are read when a screen opens them, never cached: the editor must see what
/// is on disk. Writes go through and invalidate the cache like the other writes.
impl Drop for CachedClient {
    fn drop(&mut self) {
        self.shared.state().stop = true;
        self.shared.work.notify_all();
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

    fn end_task(&self, project: &ProjectId, task: &TaskId) -> ClientResult<Vec<ReleasedLine>> {
        self.wrote(self.inner.end_task(project, task))
    }

    fn reopen_task(&self, project: &ProjectId, task: &TaskId) -> ClientResult<()> {
        self.wrote(self.inner.reopen_task(project, task))
    }

    fn snooze_task(&self, task: &TaskId, hours: u32) -> ClientResult<()> {
        self.wrote_task(task, &[Topic::Work], self.inner.snooze_task(task, hours))
    }

    fn unsnooze_task(&self, task: &TaskId) -> ClientResult<()> {
        self.wrote_task(task, &[Topic::Work], self.inner.unsnooze_task(task))
    }

    fn pin_task(&self, task: &TaskId, on: bool) -> ClientResult<()> {
        self.wrote_task(task, &[Topic::Work], self.inner.pin_task(task, on))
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

    fn execution_record(&self, task: &TaskId) -> ClientResult<Option<ExecutionView>> {
        self.read(Key::ExecutionRecord(task.clone()), |v| match v {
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
        let sent = self.inner.send_message(execution, agent, message);
        let touched = |_: &_| Change {
            execution: Some(execution.clone()),
            ..Change::of(&[Topic::Talk, Topic::Work])
        };
        self.wrote_message(sent, touched, |_| {
            let transcript = Key::Transcript(execution.clone(), agent.to_owned());
            vec![transcript, Key::Sessions(execution.clone())]
        })
    }

    fn sessions(&self, execution: &ExecutionId) -> ClientResult<Vec<AgentSession>> {
        self.read(Key::Sessions(execution.clone()), |v| match v {
            Value::Sessions(x) => Some(x.clone()),
            _ => None,
        })
    }

    fn transcript(&self, execution: &ExecutionId, agent: &str) -> ClientResult<AgentTranscript> {
        self.shared_transcript(execution, agent)
            .map(Arc::unwrap_or_clone)
    }

    fn shared_transcript(
        &self,
        execution: &ExecutionId,
        agent: &str,
    ) -> ClientResult<Arc<AgentTranscript>> {
        self.read(
            Key::Transcript(execution.clone(), agent.to_owned()),
            |v| match v {
                Value::Transcript(x) => Some(Arc::clone(x)),
                _ => None,
            },
        )
    }

    fn recent_transcript(
        &self,
        execution: &ExecutionId,
        agent: &str,
        limit: usize,
    ) -> ClientResult<AgentTranscript> {
        self.shared_recent_transcript(execution, agent, limit)
            .map(Arc::unwrap_or_clone)
    }

    fn shared_recent_transcript(
        &self,
        execution: &ExecutionId,
        agent: &str,
        limit: usize,
    ) -> ClientResult<Arc<AgentTranscript>> {
        self.read(
            Key::Recent(execution.clone(), agent.to_owned(), limit),
            |v| match v {
                Value::Transcript(x) => Some(Arc::clone(x)),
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
        self.wrote_in(Change::of(&[Topic::Chats]), self.inner.stop_chat(chat))
    }

    fn delete_chat(&self, chat: &ChatId) -> ClientResult<()> {
        self.wrote(self.inner.delete_chat(chat))
    }

    /// Images do not change and are kept by the screen (`images::ImageStore`): straight through.
    fn attachment(&self, source: &AttachmentSource, file: &str) -> ClientResult<Vec<u8>> {
        self.inner.attachment(source, file)
    }

    fn send_chat(&self, chat: &ChatId, message: OutgoingMessage) -> ClientResult<MessageDelivery> {
        let sent = self.inner.send_chat(chat, message);
        let touched = |_: &_| Change::of(&[Topic::Chats]);
        self.wrote_message(sent, touched, |_| vec![Key::Chat(chat.clone())])
    }

    fn answer_chat(&self, chat: &ChatId, request: &RequestId, allow: bool) -> ClientResult<()> {
        self.wrote_in(
            Change::of(&[Topic::Chats]),
            self.inner.answer_chat(chat, request, allow),
        )
    }

    fn look_at_files(&self) {
        let files = Change {
            topics: vec![Topic::Files],
            ..Change::default()
        };
        let event = ServiceEvent::Touched(files);
        self.shared.hear(&event);
        self.shared.broadcast(event);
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
