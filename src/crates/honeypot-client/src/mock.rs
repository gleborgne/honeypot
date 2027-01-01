//! In-memory client fed with the sample data of the design mockups (`docs/design/*.dc.html`).
//! It is the default client (`--mock`): every screen can be demoed without a service.
//!
//! The data is *user content* of the demo (task titles, agent names, YAML...), so it is written in
//! French like the mockups. Everything the UI says around it goes through `honeypot-i18n`.

use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard};
#[cfg(not(test))]
use std::time::Duration;

use jiff::Timestamp;

use honeypot_core::{ExecutionId, ExecutionStatus, ProjectId, TaskId};

use super::*;

mod beside;
pub mod board;
mod groups;
mod phones;
mod places;
mod project_sheet;
mod remote;
mod review;
mod settings;
pub mod task_attachments;
mod team;

pub use agent_review::MockAgentReview;
pub use board::MockGuide;
pub use phones::{LAN_URL, MockPhones, TAILSCALE_URL};
pub use review::MockReview;
pub use team::MockTeam;

mod accounts;
mod agent_review;
mod app_update;
mod code;
mod concierge_calls;
mod conversation_calls;
mod conversations;
mod executions;
mod launch_preview;
mod lifecycle_calls;
mod logbook;
mod machines;
mod sample;
mod service;
mod sign_in;
mod tickets;
mod tries;
mod visit;

use executions::{demo_reason, execution_view};
#[cfg(not(test))]
use sample::synth_log_entry;
use sample::{
    azure_lanes, azure_steps, clock, converse, derived_steps, sample_agent_chats, sample_chats,
    sample_decisions, sample_diff, sample_log, sample_orchestrations, sample_png, sample_tasks,
    sample_verdict, sample_verdict_criteria, task, theme_diff,
};

pub struct MockClient {
    state: Arc<Mutex<State>>,
    /// The demo root folder (projects, agents, orchestrations as files).
    pub(super) config: config::SharedMockConfig,
}

struct State {
    points: std::collections::HashMap<TaskId, board::Points>,
    /// The review screen shows a verdict (false: no reviewer submitted one).
    with_verdict: bool,
    /// What happened to the code of the review of the demo.
    review: Option<review::Demo>,
    /// The guided review of the demo, in the state of a mockup.
    guide: Option<MockGuide>,
    /// The code changed since it was read ([`MockClient::move_code`]).
    code_moved: bool,
    /// The team of the demo, in the state of a mockup.
    team: Option<team::Demo>,
    tasks: Vec<TaskCard>,
    decisions: Vec<Decision>,
    /// Who answered the decisions that are gone.
    answers: remote::Answers,
    orchestrations: Vec<OrchestrationSummary>,
    /// How many times each recipe or agent was edited ([`MockClient::edit_recipe`]).
    recipe_edits: std::collections::HashMap<String, usize>,
    /// The folders this PC says it has.
    folders: Vec<String>,
    /// Projects whose configuration folder is gone ([`MockClient::lose_project`]).
    lost: Vec<ProjectId>,
    log: Vec<LogEntry>,
    chats: Vec<ChatDetail>,
    /// Conversations with the agents of the live execution, by agent id.
    agent_chats: Vec<(String, Vec<TranscriptEntry>)>,
    /// Stopped turns and session settings.
    conversations: conversation_calls::Demo,
    subscribers: Vec<Sender<ServiceEvent>>,
    next_id: u32,
    /// Projects of the root folder added from the app.
    added: Vec<ProjectId>,
    /// Projects of the demo root folder removed from the app (they can be added again).
    removed: Vec<ProjectId>,
    /// Closed tasks, most recently closed first, with their closing time.
    closed: Vec<(TaskCard, Timestamp)>,
    /// The tasks put aside: when, and until when.
    snoozed: std::collections::HashMap<TaskId, (Timestamp, Timestamp)>,
    pinned: std::collections::HashMap<TaskId, Timestamp>,
    /// Description and criteria of the tasks created or edited in the demo.
    details: std::collections::HashMap<TaskId, (String, Vec<String>)>,
    /// The Claude quota is exhausted (the "paused quota" demo task waits on it).
    claude_paused: bool,
    accounts: accounts::Demo,
    /// The images of the task descriptions, by task.
    task_files: Vec<(TaskId, task_attachments::MockFile)>,
    /// The concierge: its digest, its agent file and its settings.
    concierge: super::concierge::MockState,
    /// Threads, agents and documents of the tasks.
    board: board::Demo,
    /// The groups of projects.
    tree: honeypot_core::ProjectTree,
    /// Where the demo tasks work: folders, commits, files.
    places: places::Demo,
    /// The demo phone access.
    phones: phones::Demo,
    /// Until when the human saw what the tasks did.
    visit: honeypot_core::Visit,
    tries: Vec<tries::Tried>,
    /// The sheets of the projects.
    sheets: project_sheet::Demo,
    code: code::Demo,
    logbooks: logbook::Demo,
    agent_review: agent_review::Demo,
    tickets: tickets::Tickets,
    /// The conversations opened with one more agent ([`LaunchOptions::chat`]).
    beside: Vec<beside::Beside>,
}

/// Projects of the demo root folder that are active at first.
const BASE_PROJECTS: [&str; 5] = ["honeypot", "inwink-front", "api-events", "api", "site-web"];

/// Projects of the demo root folder that are not added at first.
const ADDABLE: [&str; 2] = ["docs-site", "mobile-app"];

/// The task whose execution has the full demo data (lanes, log, checkpoints).
const LIVE_TASK: &str = "t-azure";

/// Human name of a demo project (`name` of its `projet.yaml`).
fn mock_project_name(id: &str) -> String {
    match id {
        "honeypot" => "HoneyPot".into(),
        "inwink-front" => "Inwink Front".into(),
        "api-events" => "API Événements".into(),
        "api" => "API".into(),
        "site-web" => "Site web".into(),
        "docs-site" => "Site de documentation".into(),
        "mobile-app" => "App mobile".into(),
        other => other.into(),
    }
}

/// The demo's "now": the first time it is asked. The demo times (step starts, last agent
/// activity) are set against it, so they age like real ones while the app runs.
fn mock_epoch() -> Timestamp {
    static EPOCH: std::sync::OnceLock<Timestamp> = std::sync::OnceLock::new();
    *EPOCH.get_or_init(Timestamp::now)
}

/// `seconds` before the demo's "now".
fn mock_ago(seconds: i64) -> Timestamp {
    mock_epoch() - jiff::SignedDuration::from_secs(seconds)
}

impl MockClient {
    /// The open demo tasks whose orchestration is `name`.
    pub(super) fn tasks_running(&self, name: &str) -> Vec<super::config::TaskUse> {
        self.lock()
            .tasks
            .iter()
            .filter(|t| t.orchestration == name)
            .filter(|t| {
                !matches!(
                    t.status,
                    Some(ExecutionStatus::Succeeded | ExecutionStatus::Cancelled)
                )
            })
            .map(|t| super::config::TaskUse {
                project: t.project.clone(),
                id: t.id.to_string(),
                title: t.title.clone(),
            })
            .collect()
    }

    /// A demo without any decision.
    fn without_decisions(self) -> Self {
        {
            let mut s = self.lock();
            s.decisions.clear();
            for card in &mut s.tasks {
                card.badges.retain(|b| {
                    !matches!(
                        b,
                        Badge::PermissionAsked
                            | Badge::PlanToValidate
                            | Badge::Question
                            | Badge::StepFailed
                    )
                });
            }
        }
        self
    }

    /// A demo where nothing waits for the human at all (the calm Board): no decision, the tasks
    /// that waited for an answer run again, the failed and stopped ones are gone.
    pub fn without_waiting(self) -> Self {
        let this = self.without_decisions();
        {
            let mut s = this.lock();
            s.tasks.retain(|card| {
                !matches!(
                    card.status,
                    Some(
                        ExecutionStatus::Failed
                            | ExecutionStatus::Interrupted
                            | ExecutionStatus::PausedQuota
                    )
                )
            });
            s.claude_paused = false;
            for card in &mut s.tasks {
                if matches!(
                    card.status,
                    Some(ExecutionStatus::WaitingAnswer | ExecutionStatus::WaitingReview)
                ) {
                    card.status = Some(ExecutionStatus::Running);
                    card.human_step = None;
                    card.activity.last_event_at = Some(mock_ago(40));
                }
            }
        }
        this
    }

    /// A demo with no active project (the empty state of the projects page).
    pub fn without_projects(self) -> Self {
        {
            let mut s = self.lock();
            s.removed = BASE_PROJECTS.iter().map(|p| ProjectId::from(*p)).collect();
            s.tasks.clear();
            s.decisions.clear();
        }
        self
    }

    /// A demo with the concierge in a given state (the digest on the Board, its settings page).
    pub fn with_concierge(self, case: super::concierge::MockCase) -> Self {
        self.lock().concierge = super::concierge::MockState::new(case, mock_ago);
        self
    }

    /// A demo whose reviews carry no verdict of an agent.
    pub fn without_verdict(self) -> Self {
        let mut state = self.lock();
        state.with_verdict = false;
        for decision in &mut state.decisions {
            if let DecisionBody::DiffReview { verdict, .. } = &mut decision.body {
                *verdict = None;
            }
        }
        drop(state);
        self
    }

    pub fn new() -> Self {
        let state = Arc::new(Mutex::new(State {
            with_verdict: true,
            review: None,
            guide: None,
            code_moved: false,
            team: None,
            tasks: sample_tasks(),
            decisions: sample_decisions(),
            answers: Default::default(),
            orchestrations: sample_orchestrations(),
            recipe_edits: Default::default(),
            folders: vec!["/home/demo".into()],
            lost: Vec::new(),
            log: sample_log(),
            chats: project_sheet::with_talk(sample_chats()),
            agent_chats: [sample_agent_chats(), board::sample_agent_chats()].concat(),
            conversations: conversation_calls::Demo::default(),
            subscribers: Vec::new(),
            next_id: 1,
            added: Vec::new(),
            removed: Vec::new(),
            closed: Vec::new(),
            snoozed: Default::default(),
            pinned: Default::default(),
            details: task_attachments::sample_details(),
            claude_paused: true,
            accounts: accounts::Demo::default(),
            points: board::sample_points(),
            task_files: task_attachments::sample_files(),
            concierge: super::concierge::MockState::new(
                super::concierge::MockCase::Digest,
                mock_ago,
            ),
            board: board::Demo::new(),
            tree: groups::sample_tree(),
            places: places::Demo::new(),
            phones: phones::Demo::new(),
            visit: visit::sample_visit(),
            tries: tries::sample_tries(),
            sheets: project_sheet::Demo::new(),
            code: code::Demo::default(),
            logbooks: logbook::sample_logbooks(),
            agent_review: agent_review::Demo::default(),
            tickets: tickets::Tickets::default(),
            beside: Vec::new(),
        }));
        // The "live" agent writes a new journal line every 1.5 s.
        #[cfg(not(test))]
        {
            let ticking = Arc::clone(&state);
            std::thread::spawn(move || {
                let mut n = 0usize;
                loop {
                    std::thread::sleep(Duration::from_millis(1500));
                    n += 1;
                    let mut s = ticking.lock().expect("mock state");
                    let entry = synth_log_entry(s.log.len() + n);
                    s.log.push(entry.clone());
                    let event = ServiceEvent::Log {
                        execution: exec_id(LIVE_TASK),
                        entry,
                    };
                    s.subscribers.retain(|tx| tx.send(event.clone()).is_ok());
                }
            });
        }
        Self {
            state,
            config: Default::default(),
        }
    }

    /// Lists a project created from the app.
    pub(super) fn add_mock_project(&self, project: &ProjectId) {
        let mut s = self.lock();
        s.removed.retain(|p| p != project);
        if !s.added.contains(project) && !BASE_PROJECTS.contains(&project.as_str()) {
            s.added.push(project.clone());
        }
        s.changed();
    }

    /// What the service's `config_changed` frame does: screens read again.
    pub(super) fn notify_changed(&self) {
        self.lock().changed();
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("mock state")
    }
}

impl Default for MockClient {
    fn default() -> Self {
        Self::new()
    }
}

impl State {
    fn changed(&mut self) {
        self.subscribers
            .retain(|tx| tx.send(ServiceEvent::Changed).is_ok());
    }

    fn reopen(&mut self, id: &TaskId) {
        if let Some(at) = self.closed.iter().position(|(card, _)| &card.id == id) {
            let (card, _) = self.closed.remove(at);
            self.tasks.push(card);
        }
    }

    fn task_mut(&mut self, id: &TaskId) -> ClientResult<&mut TaskCard> {
        self.tasks
            .iter_mut()
            .chain(self.closed.iter_mut().map(|(card, _)| card))
            .find(|t| &t.id == id)
            .ok_or_else(|| ClientError::NotFound(id.to_string()))
    }
}

fn exec_id(task: &str) -> ExecutionId {
    ExecutionId::from(format!("exec-{task}"))
}

fn task_of_exec(id: &ExecutionId) -> TaskId {
    if id.as_str() == OLDER_EXEC {
        return TaskId::from("t-journal");
    }
    let task = id.as_str().trim_start_matches("exec-");
    TaskId::from(beside::task_part(task))
}

/// The older execution of the demo history (the task `t-journal` ran twice).
const OLDER_EXEC: &str = "exec-t-journal-1";

#[cfg(test)]
mod tests;
