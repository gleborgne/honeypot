//! In-memory client fed with the sample data of the design mockups (`docs/design/*.dc.html`).
//! It is the default client (`--mock`): every screen can be demoed without a service.
//!
//! The data is *user content* of the demo (task titles, agent names, YAML...), so it is written in
//! French like the mockups. Everything the UI says around it goes through `honeypot-i18n`.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use jiff::Timestamp;

use honeypot_core::{
    ChatId, ExecutionId, ExecutionStatus, ProjectId, RequestId, StepId, StepState, TaskId,
};

use super::*;

pub(crate) mod task_attachments;
mod workstreams;

pub struct MockClient {
    state: Arc<Mutex<State>>,
    /// The demo root folder (projects, agents, orchestrations as files).
    pub(super) config: config::SharedMockConfig,
}

struct State {
    /// The review screen shows a verdict (false: no reviewer submitted one).
    with_verdict: bool,
    tasks: Vec<TaskCard>,
    decisions: Vec<Decision>,
    orchestrations: Vec<OrchestrationSummary>,
    log: Vec<LogEntry>,
    chats: Vec<ChatDetail>,
    /// Conversations with the agents of the live execution, by agent id.
    agent_chats: Vec<(String, Vec<TranscriptEntry>)>,
    subscribers: Vec<Sender<ServiceEvent>>,
    next_id: u32,
    /// Projects of the root folder added from the app.
    added: Vec<ProjectId>,
    /// Projects of the demo root folder removed from the app (they can be added again).
    removed: Vec<ProjectId>,
    /// Closed tasks, most recently closed first, with their closing time.
    closed: Vec<(TaskCard, Timestamp)>,
    /// Description and criteria of the tasks created or edited in the demo.
    details: std::collections::HashMap<TaskId, (String, Vec<String>)>,
    /// The Claude quota is exhausted (the "paused quota" demo task waits on it).
    claude_paused: bool,
    /// The workstreams, by parent task.
    workstreams: Vec<(TaskId, Workstream)>,
    /// The questions the workstream agents routed to their parent.
    routed: Vec<RoutedQuestion>,
    /// The images of the task descriptions, by task.
    task_files: Vec<(TaskId, task_attachments::MockFile)>,
    /// The concierge: its digest, its agent file and its settings.
    concierge: super::concierge::MockState,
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

    /// A demo where nothing waits for the human (the empty inbox).
    pub fn without_decisions(self) -> Self {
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

    /// A demo where nothing waits for the human at all (the calm Home): no decision, the tasks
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

    /// A demo with the concierge in a given state (the digest on the Home, its settings page).
    pub fn with_concierge(self, case: super::concierge::MockCase) -> Self {
        self.lock().concierge = super::concierge::MockState::new(case, mock_ago);
        self
    }

    /// A demo whose reviews carry no verdict of an agent.
    pub fn without_verdict(self) -> Self {
        self.lock().with_verdict = false;
        self
    }

    pub fn new() -> Self {
        let state = Arc::new(Mutex::new(State {
            with_verdict: true,
            tasks: sample_tasks(),
            decisions: sample_decisions(),
            orchestrations: sample_orchestrations(),
            log: sample_log(),
            chats: sample_chats(),
            agent_chats: sample_agent_chats(),
            subscribers: Vec::new(),
            next_id: 1,
            added: Vec::new(),
            removed: Vec::new(),
            closed: Vec::new(),
            details: task_attachments::sample_details(),
            claude_paused: true,
            workstreams: workstreams::sample_workstreams(),
            routed: workstreams::sample_routed(),
            task_files: task_attachments::sample_files(),
            concierge: super::concierge::MockState::new(
                super::concierge::MockCase::Digest,
                mock_ago,
            ),
        }));
        // The "live" agent writes a new journal line every 1.5 s.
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

    fn task_mut(&mut self, id: &TaskId) -> ClientResult<&mut TaskCard> {
        self.tasks
            .iter_mut()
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
    TaskId::from(id.as_str().trim_start_matches("exec-"))
}

/// The older execution of the demo history (the task `t-journal` ran twice).
const OLDER_EXEC: &str = "exec-t-journal-1";

/// Why a demo execution failed, stopped or paused (the service's text, user content).
fn demo_reason(id: &ExecutionId, status: ExecutionStatus) -> Option<String> {
    let text = match status {
        ExecutionStatus::Failed if id.as_str() == OLDER_EXEC => {
            "l'étape implementation a échoué 3 fois : cargo test sort en erreur (journal::upgrade)"
        }
        ExecutionStatus::Failed => {
            "l'étape tests a échoué : 3 tests de kanban::load sont rouges après 2 essais"
        }
        ExecutionStatus::Interrupted => "le service s'est arrêté pendant l'exécution",
        ExecutionStatus::PausedQuota => "quota claude épuisé : l'agent reprendra à son retour",
        ExecutionStatus::Cancelled => "annulée par vous",
        _ => return None,
    };
    Some(text.to_owned())
}

/// Who works on each demo step, with which harness and model.
fn demo_step_agents(steps: &[StepView]) -> std::collections::BTreeMap<String, Vec<StepAgent>> {
    let agent = |name: &str, harness: &str, model: &str, role| StepAgent {
        name: name.into(),
        harness: harness.into(),
        model: Some(model.into()),
        role,
    };
    steps
        .iter()
        .filter_map(|step| {
            let id = step.id.as_str();
            let agents = match step.kind {
                StepKind::Agent if id.contains("spec") || id.contains("analy") => {
                    vec![agent("analyste", "codex", "gpt-5", AgentRole::Step)]
                }
                StepKind::Agent if id.contains("test") => {
                    vec![agent("testeur", "claude", "sonnet", AgentRole::Step)]
                }
                StepKind::Agent => vec![agent("dev", "claude", "sonnet", AgentRole::Step)],
                StepKind::Supervised => vec![
                    agent("superviseur", "claude", "opus", AgentRole::Supervisor),
                    agent("dev", "claude", "sonnet", AgentRole::SubAgent),
                    agent("dev-codex", "codex", "gpt-5", AgentRole::SubAgent),
                ],
                StepKind::Loop => vec![agent("review-adverse", "codex", "gpt-5", AgentRole::Step)],
                StepKind::HumanGate | StepKind::Action => return None,
            };
            Some((id.to_owned(), agents))
        })
        .collect()
}

/// The cockpit view of a demo execution (`id`) of `card`, in `status`.
fn execution_view(
    s: &State,
    card: &TaskCard,
    id: ExecutionId,
    status: ExecutionStatus,
) -> ExecutionView {
    let task = &card.id;
    let orch = s.orchestrations.iter().find(|o| o.id == card.orchestration);
    let live = task.as_str() == LIVE_TASK && id == exec_id(LIVE_TASK);
    let steps: Vec<StepView> = if live {
        azure_steps()
    } else {
        orch.map(|o| derived_steps(o, card.steps_done, status))
            .unwrap_or_default()
    };
    let current = steps
        .iter()
        .position(|st| {
            matches!(
                st.state,
                StepState::Running | StepState::WaitingHuman | StepState::Failed
            )
        })
        .or_else(|| steps.iter().position(|st| st.state == StepState::Queued))
        .unwrap_or(steps.len().saturating_sub(1));
    let slug: String = card
        .title
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(12)
        .collect::<String>()
        .to_lowercase();
    let mut checkpoints: Vec<Checkpoint> = steps
        .iter()
        .filter(|st| st.state == StepState::Succeeded)
        .enumerate()
        .map(|(i, st)| Checkpoint {
            id: format!("cp-{}", st.id),
            label: CheckpointLabel::AfterStep(st.id.clone()),
            minutes_ago: 30u32.saturating_sub(6 * i as u32),
        })
        .collect();
    let mut artifacts = vec![ArtifactRef {
        name: "task.md".into(),
        produced_by: Producer::You,
    }];
    if card.steps_done >= 1 {
        artifacts.push(ArtifactRef {
            name: "plan.md".into(),
            produced_by: Producer::Agent("analyste".into()),
        });
    }
    let mut lanes = Vec::new();
    let mut diff_stats = if card.steps_done >= 2 {
        DiffStats {
            files: 3 + card.steps_done as u32,
            added: 40 * card.steps_done as u32,
            removed: 9 * card.steps_done as u32,
        }
    } else {
        DiffStats::default()
    };
    if live {
        checkpoints = vec![
            Checkpoint {
                id: "cp-validation-plan".into(),
                label: CheckpointLabel::AfterStep(StepId::from("validation-plan")),
                minutes_ago: 18,
            },
            Checkpoint {
                id: "cp-dev-3".into(),
                label: CheckpointLabel::AgentFinished("dev-3".into()),
                minutes_ago: 6,
            },
            Checkpoint {
                id: "cp-tests".into(),
                label: CheckpointLabel::TestsGreen,
                minutes_ago: 1,
            },
        ];
        artifacts.push(ArtifactRef {
            name: "ado_mapping.json".into(),
            produced_by: Producer::Agent("dev-2".into()),
        });
        artifacts.push(ArtifactRef {
            name: "execution.diff".into(),
            produced_by: Producer::Engine,
        });
        lanes = azure_lanes();
        diff_stats = DiffStats {
            files: 9,
            added: 214,
            removed: 37,
        };
    }
    let current_id = steps.get(current).map(|st| st.id.clone());
    let queue = match (task.as_str(), status) {
        (_, ExecutionStatus::PausedQuota) => vec![QueuedStep {
            step: current_id,
            quota: "claude".into(),
            reason: QueueReason::QuotaPaused,
        }],
        ("t-quota", ExecutionStatus::Running) => vec![QueuedStep {
            step: Some(StepId::from("review")),
            quota: "codex".into(),
            reason: QueueReason::HarnessLimit(3),
        }],
        _ => Vec::new(),
    };
    let status_minutes = match status {
        ExecutionStatus::Failed => 12,
        ExecutionStatus::Interrupted => 47,
        ExecutionStatus::PausedQuota => 8,
        ExecutionStatus::WaitingAnswer | ExecutionStatus::WaitingReview => 5,
        _ => card.minutes.unwrap_or(3),
    };
    let workdir = std::env::current_dir()
        .map(|d| d.display().to_string())
        .unwrap_or_else(|_| ".".into());
    let older = id.as_str() == OLDER_EXEC;
    ExecutionView {
        reason: demo_reason(&id, status),
        id,
        task: task.clone(),
        orchestration: card.orchestration.clone(),
        status,
        mode: WorkMode::Worktree,
        branch: Some(if live {
            "hp/import-ado".to_owned()
        } else {
            format!("hp/{slug}")
        }),
        repos: vec!["honeypot-core".into(), "honeypot-ui".into()],
        minutes: if older { 22 } else { card.minutes.unwrap_or(0) },
        step_agents: demo_step_agents(&steps),
        steps,
        current_step: current,
        lanes,
        checkpoints,
        artifacts,
        next_decision: live.then(|| NextDecision {
            step: StepId::from("relecture-humaine"),
            in_minutes: 25,
        }),
        diff_stats,
        workdirs: vec![workdir],
        status_minutes: Some(if older { 2 * 1440 } else { status_minutes }),
        queue,
    }
}

impl LifecycleClient for MockClient {
    fn task_info(&self, task: &TaskId) -> ClientResult<TaskInfo> {
        let s = self.lock();
        let card = s
            .tasks
            .iter()
            .find(|t| &t.id == task)
            .ok_or_else(|| ClientError::NotFound(task.to_string()))?;
        let (description, criteria) = s.details.get(task).cloned().unwrap_or_else(|| {
            (
                format!(
                    "{}.\n\nLe comportement actuel gêne les utilisateurs du back-office : \
                     voir le ticket pour le contexte.",
                    card.title
                ),
                vec![
                    "les tests existants passent".into(),
                    "le comportement est couvert par un test".into(),
                ],
            )
        });
        let ticket = card.ticket.as_ref().map(|t| {
            let number: String = t.chars().filter(char::is_ascii_digit).collect();
            format!("https://dev.azure.com/demo/honeypot/_workitems/edit/{number}")
        });
        let mut executions = Vec::new();
        if let Some(status) = card.status {
            executions.push(ExecutionSummary {
                id: exec_id(task.as_str()),
                orchestration: card.orchestration.clone(),
                status: Some(status),
                minutes_ago: card.minutes.unwrap_or(40),
            });
        }
        if task.as_str() == "t-journal" {
            executions.push(ExecutionSummary {
                id: ExecutionId::from(OLDER_EXEC),
                orchestration: card.orchestration.clone(),
                status: Some(ExecutionStatus::Failed),
                minutes_ago: 2 * 1440,
            });
        }
        Ok(TaskInfo {
            description,
            criteria,
            ticket,
            executions,
        })
    }

    fn execution_by_id(
        &self,
        task: &TaskId,
        execution: &ExecutionId,
    ) -> ClientResult<ExecutionView> {
        let s = self.lock();
        let card = s
            .tasks
            .iter()
            .find(|t| &t.id == task)
            .ok_or_else(|| ClientError::NotFound(task.to_string()))?;
        if execution.as_str() == OLDER_EXEC && task.as_str() == "t-journal" {
            let mut older = card.clone();
            older.steps_done = 2;
            return Ok(execution_view(
                &s,
                &older,
                execution.clone(),
                ExecutionStatus::Failed,
            ));
        }
        match card.status {
            Some(status) if *execution == exec_id(task.as_str()) => {
                Ok(execution_view(&s, card, execution.clone(), status))
            }
            _ => Err(ClientError::NotFound(execution.to_string())),
        }
    }

    fn quotas(&self) -> ClientResult<Vec<QuotaState>> {
        let s = self.lock();
        Ok(vec![
            QuotaState {
                quota: "claude".into(),
                paused: s.claude_paused,
                running: 3,
                queued: u32::from(s.claude_paused),
                limit: Some(4),
            },
            QuotaState {
                quota: "codex".into(),
                paused: false,
                running: 3,
                queued: 1,
                limit: Some(3),
            },
        ])
    }

    fn cancel_execution(&self, execution: &ExecutionId) -> ClientResult<()> {
        let mut s = self.lock();
        let card = s.task_mut(&task_of_exec(execution))?;
        if card.status.is_none_or(api::is_final) {
            return Err(ClientError::Api {
                code: "not_running".into(),
                message: "the execution is not running".into(),
            });
        }
        card.status = Some(ExecutionStatus::Cancelled);
        s.changed();
        Ok(())
    }

    fn rewind(&self, execution: &ExecutionId, _step: &str, force: bool) -> ClientResult<()> {
        let mut s = self.lock();
        let task = task_of_exec(execution);
        // The demo task `t-cache` shares its branch with another execution.
        if task.as_str() == "t-cache" && !force {
            return Err(ClientError::Api {
                code: "rollback_blocked".into(),
                message: "other executions work on the same branch".into(),
            });
        }
        let card = s.task_mut(&task)?;
        card.steps_done = card.steps_done.saturating_sub(1);
        card.status = Some(ExecutionStatus::Running);
        s.changed();
        Ok(())
    }

    fn retry_quota(&self, quota: &str) -> ClientResult<()> {
        let mut s = self.lock();
        if quota == "claude" {
            s.claude_paused = false;
            for card in &mut s.tasks {
                if card.status == Some(ExecutionStatus::PausedQuota) {
                    card.status = Some(ExecutionStatus::Running);
                }
            }
        }
        s.changed();
        Ok(())
    }
}

impl ServiceClient for MockClient {
    fn projects(&self) -> ClientResult<Vec<ProjectSummary>> {
        let s = self.lock();
        let active = |p: &str| {
            s.tasks
                .iter()
                .filter(|t| {
                    t.project.as_str() == p
                        && !matches!(
                            t.status,
                            Some(ExecutionStatus::Succeeded | ExecutionStatus::Cancelled)
                        )
                })
                .count()
        };
        let mk = |id: &str, repos: &[&str]| ProjectSummary {
            id: ProjectId::from(id),
            name: mock_project_name(id),
            repos: repos.iter().map(|r| r.to_string()).collect(),
            active_tasks: active(id),
        };
        let mut projects = vec![
            mk("honeypot", &["honeypot-core", "honeypot-ui"]),
            mk("inwink-front", &["front", "design-system"]),
            mk("api-events", &["api", "workers"]),
            mk("api", &["api"]),
            mk("site-web", &["site"]),
        ];
        projects.retain(|p| !s.removed.contains(&p.id));
        projects.extend(s.added.iter().map(|p| mk(p.as_str(), &["main"])));
        Ok(projects)
    }

    fn addable_projects(&self) -> ClientResult<Vec<ProjectId>> {
        let s = self.lock();
        Ok(ADDABLE
            .iter()
            .map(|p| ProjectId::from(*p))
            .filter(|p| !s.added.contains(p))
            .chain(s.removed.iter().cloned())
            .collect())
    }

    fn add_project(&self, project: &ProjectId) -> ClientResult<()> {
        let mut s = self.lock();
        if s.removed.contains(project) {
            s.removed.retain(|p| p != project);
            s.changed();
            return Ok(());
        }
        if !ADDABLE.contains(&project.as_str()) {
            return Err(ClientError::NotFound(project.to_string()));
        }
        if !s.added.contains(project) {
            s.added.push(project.clone());
        }
        s.changed();
        Ok(())
    }

    fn remove_project(&self, project: &ProjectId) -> ClientResult<()> {
        let mut s = self.lock();
        let listed = BASE_PROJECTS.contains(&project.as_str()) && !s.removed.contains(project)
            || s.added.contains(project);
        if !listed {
            return Err(ClientError::Api {
                code: "unknown_project".into(),
                message: format!("project {project} is not added"),
            });
        }
        if crate::viewmodel::running_executions(&s.tasks, project) > 0 {
            return Err(ClientError::Api {
                code: "project_busy".into(),
                message: format!("project {project} has running executions"),
            });
        }
        if s.added.contains(project) {
            s.added.retain(|p| p != project);
        } else {
            s.removed.push(project.clone());
        }
        s.changed();
        Ok(())
    }

    fn counters(&self) -> ClientResult<Counters> {
        let s = self.lock();
        let count = |st: ExecutionStatus| s.tasks.iter().filter(|t| t.status == Some(st)).count();
        Ok(Counters {
            running: count(ExecutionStatus::Running),
            queued: count(ExecutionStatus::Queued),
            harnesses: vec![
                HarnessUsage {
                    name: "Claude".into(),
                    used: 3,
                    total: 4,
                },
                HarnessUsage {
                    name: "Codex".into(),
                    used: 2,
                    total: 3,
                },
            ],
        })
    }

    fn kanban(&self) -> ClientResult<Vec<TaskCard>> {
        Ok(self.lock().cards())
    }

    fn create_task(&self, request: NewTaskRequest) -> ClientResult<TaskId> {
        let mut s = self.lock();
        let id = TaskId::from(format!("t-new-{}", s.next_id));
        s.next_id += 1;
        let steps_total = s
            .orchestrations
            .iter()
            .find(|o| o.id == request.options.orchestration)
            .map_or(1, |o| o.steps.len());
        let start = matches!(request.launch, LaunchWhen::Now);
        s.details.insert(
            id.clone(),
            (request.description.clone(), request.criteria.clone()),
        );
        s.tasks.push(TaskCard {
            id: id.clone(),
            project_name: mock_project_name(request.project.as_str()),
            project: request.project,
            title: request.title,
            orchestration: request.options.orchestration,
            status: start.then_some(ExecutionStatus::Running),
            steps_total,
            steps_done: 0,
            human_step: None,
            current_step: None,
            minutes: start.then_some(0),
            badges: match request.launch {
                LaunchWhen::At(when) => api::parse_local_time(&when, Timestamp::now())
                    .map(|at| vec![Badge::Scheduled(at)])
                    .unwrap_or_default(),
                _ => Vec::new(),
            },
            ticket: request.ticket,
            depends_on: request.depends_on.into_iter().collect(),
            depends_on_title: None,
            activity: TaskActivity {
                step_number: start.then_some(1),
                step_started_at: start.then(Timestamp::now),
                last_event_at: start.then(Timestamp::now),
                started_at: start.then(Timestamp::now),
                ..Default::default()
            },
            parent: None,
            workstreams: None,
        });
        s.changed();
        Ok(id)
    }

    fn start_execution(&self, task: &TaskId, options: LaunchOptions) -> ClientResult<ExecutionId> {
        let mut s = self.lock();
        let steps_total = s
            .orchestrations
            .iter()
            .find(|o| o.id == options.orchestration)
            .map(|o| o.steps.len());
        let card = s.task_mut(task)?;
        card.status = Some(ExecutionStatus::Running);
        card.orchestration = options.orchestration;
        if let Some(n) = steps_total {
            card.steps_total = n;
        }
        card.steps_done = 0;
        card.minutes = Some(0);
        card.badges.clear();
        s.changed();
        Ok(exec_id(task.as_str()))
    }

    fn closed_tasks(&self) -> ClientResult<Vec<ClosedTask>> {
        Ok(self
            .lock()
            .closed
            .iter()
            .map(|(card, at)| ClosedTask {
                id: card.id.clone(),
                project: card.project.clone(),
                title: card.title.clone(),
                closed_at: Some(*at),
            })
            .collect())
    }

    fn close_task(&self, _: &ProjectId, task: &TaskId) -> ClientResult<Vec<ReleasedLine>> {
        let mut s = self.lock();
        let card = s.task_mut(task)?.clone();
        if !card.status.is_some_and(api::is_final) {
            return Err(ClientError::Api {
                code: "execution_active".into(),
                message: "the task has an execution in progress".into(),
            });
        }
        if s.has_open_workstream(task) {
            return Err(ClientError::Api {
                code: "workstream_active".into(),
                message: "a workstream of the task still runs".into(),
            });
        }
        s.tasks.retain(|t| &t.id != task);
        s.closed.insert(0, (card, Timestamp::now()));
        s.changed();
        let exec = exec_id(task.as_str());
        let line = |kind: &str, target: String, outcome, reason: Option<&str>| ReleasedLine {
            kind: kind.into(),
            repo: Some("app".into()),
            target,
            outcome,
            reason: reason.map(Into::into),
            error: None,
        };
        Ok(vec![
            line(
                "worktree",
                format!("…/executions/{exec}/worktrees/app"),
                ReleaseOutcome::Freed,
                None,
            ),
            line(
                "checkpoint_refs",
                format!("refs/honeypot/{exec}/"),
                ReleaseOutcome::Freed,
                None,
            ),
            line(
                "branch",
                format!("hp/{exec}"),
                ReleaseOutcome::Kept,
                Some("unmerged"),
            ),
        ])
    }

    fn reopen_task(&self, _: &ProjectId, task: &TaskId) -> ClientResult<()> {
        let mut s = self.lock();
        let at = s
            .closed
            .iter()
            .position(|(card, _)| &card.id == task)
            .ok_or_else(|| ClientError::NotFound(task.to_string()))?;
        let (card, _) = s.closed.remove(at);
        s.tasks.push(card);
        s.changed();
        Ok(())
    }

    fn task_fields(&self, task: &TaskId) -> ClientResult<TaskFields> {
        let mut s = self.lock();
        let card = s.task_mut(task)?;
        let (project, title, depends_on) = (
            card.project.clone(),
            card.title.clone(),
            card.depends_on.first().cloned(),
        );
        let (description, criteria) = s.details.get(task).cloned().unwrap_or_default();
        Ok(TaskFields {
            project,
            title,
            description,
            criteria,
            depends_on,
        })
    }

    fn update_task(&self, task: &TaskId, edit: TaskEdit) -> ClientResult<()> {
        let mut s = self.lock();
        let card = s.task_mut(task)?;
        card.title = edit.title;
        card.depends_on = edit.depends_on.into_iter().collect();
        card.depends_on_title = None;
        s.details
            .insert(task.clone(), (edit.description, edit.criteria));
        s.changed();
        Ok(())
    }

    fn reorder_todo(&self, project: &ProjectId, order: Vec<TaskId>) -> ClientResult<()> {
        let mut s = self.lock();
        let slots: Vec<usize> = s
            .tasks
            .iter()
            .enumerate()
            .filter(|(_, t)| &t.project == project && t.status.is_none())
            .map(|(i, _)| i)
            .collect();
        let sorted: Vec<TaskCard> = order
            .iter()
            .filter_map(|id| s.tasks.iter().find(|t| &t.id == id).cloned())
            .collect();
        for (slot, card) in slots.into_iter().zip(sorted) {
            s.tasks[slot] = card;
        }
        s.changed();
        Ok(())
    }

    fn execution(&self, task: &TaskId) -> ClientResult<Option<ExecutionView>> {
        let s = self.lock();
        let card = s
            .tasks
            .iter()
            .find(|t| &t.id == task)
            .ok_or_else(|| ClientError::NotFound(task.to_string()))?;
        let Some(status) = card.status else {
            return Ok(None);
        };
        Ok(Some(execution_view(
            &s,
            card,
            exec_id(task.as_str()),
            status,
        )))
    }

    fn control(&self, execution: &ExecutionId, action: ControlAction) -> ClientResult<()> {
        let mut s = self.lock();
        let task = task_of_exec(execution);
        match action {
            ControlAction::Pause => s.task_mut(&task)?.status = Some(ExecutionStatus::Paused),
            ControlAction::Resume => {
                let card = s.task_mut(&task)?;
                if !matches!(
                    card.status,
                    Some(
                        ExecutionStatus::Paused
                            | ExecutionStatus::Interrupted
                            | ExecutionStatus::PausedQuota
                    )
                ) {
                    return Err(ClientError::Api {
                        code: "not_running".into(),
                        message: "the execution is not running".into(),
                    });
                }
                card.status = Some(ExecutionStatus::Running);
            }
            ControlAction::CancelStep => {
                let card = s.task_mut(&task)?;
                card.steps_done = card.steps_done.saturating_sub(1);
            }
        }
        s.changed();
        Ok(())
    }

    fn send_message(
        &self,
        execution: &ExecutionId,
        agent: &str,
        message: OutgoingMessage,
    ) -> ClientResult<MessageDelivery> {
        let mut s = self.lock();
        let entries = s
            .agent_chats
            .iter_mut()
            .find(|(id, _)| id == agent)
            .map(|(_, entries)| entries)
            .ok_or_else(|| ClientError::NotFound(agent.to_owned()))?;
        converse(entries, &message, "(réponse simulée de l'agent)");
        let entry = LogEntry {
            time: clock(s.log.len()),
            kind: LogKind::You,
            text: format!("« {} » ({agent})", message.text),
            fact: LogFact::Instruction,
            ..Default::default()
        };
        s.log.push(entry.clone());
        let event = ServiceEvent::Log {
            execution: execution.clone(),
            entry,
        };
        s.subscribers.retain(|tx| tx.send(event.clone()).is_ok());
        s.changed();
        Ok(MessageDelivery::Immediate)
    }

    fn sessions(&self, execution: &ExecutionId) -> ClientResult<Vec<AgentSession>> {
        if task_of_exec(execution).as_str() != LIVE_TASK {
            return Ok(Vec::new());
        }
        let s = self.lock();
        Ok(azure_lanes()
            .into_iter()
            .map(|lane| {
                let entries = s
                    .agent_chats
                    .iter()
                    .find(|(id, _)| id == &lane.name)
                    .map_or(0, |(_, e)| e.len());
                let (harness, model) = lane
                    .harness
                    .split_once(" · ")
                    .map_or((lane.harness.clone(), None), |(h, m)| {
                        (h.to_owned(), Some(m.to_owned()))
                    });
                AgentSession {
                    name: lane
                        .name
                        .trim_end_matches(|c: char| c.is_ascii_digit() || c == '-')
                        .into(),
                    agent: lane.name,
                    step: "implementation".into(),
                    harness,
                    model,
                    messages: entries,
                    live: (lane.status != LaneStatus::Finished).then_some(LiveSession {
                        busy: lane.status == LaneStatus::Writing,
                        accepts_images: true,
                        queues_mid_turn: false,
                    }),
                }
            })
            .collect())
    }

    fn transcript(&self, execution: &ExecutionId, agent: &str) -> ClientResult<AgentTranscript> {
        let live = self
            .sessions(execution)?
            .into_iter()
            .find(|s| s.agent == agent)
            .ok_or_else(|| ClientError::NotFound(agent.to_owned()))?
            .live;
        let entries = self
            .lock()
            .agent_chats
            .iter()
            .find(|(id, _)| id == agent)
            .map(|(_, e)| e.clone())
            .unwrap_or_default();
        Ok(AgentTranscript {
            agent: agent.to_owned(),
            live,
            entries,
        })
    }

    fn log(&self, _execution: &ExecutionId) -> ClientResult<Vec<LogEntry>> {
        Ok(self.lock().log.clone())
    }

    fn diff(&self, _execution: &ExecutionId) -> ClientResult<DiffData> {
        Ok(DiffData {
            files: vec![
                sample_diff("src/tickets/azure.rs", 42, 3),
                sample_diff("src/tickets/mapping.rs", 18, 6),
                sample_diff("src/tickets/mod.rs", 6, 0),
                sample_diff("crates/honeypot-service/src/api.rs", 21, 9),
                sample_diff("tests/azure_fake_server.rs", 64, 0),
            ],
        })
    }

    fn artifact(&self, _execution: &ExecutionId, name: &str) -> ClientResult<String> {
        Ok(match name {
            "task.md" => "# Import des tickets Azure DevOps\n\nQuand je colle un lien de ticket Azure DevOps, HoneyPot crée la tâche avec le titre, la description et les critères du ticket.\n\n## Critères de réussite\n1. Coller un lien de ticket crée une tâche avec ce lien.\n2. Le lien est visible sur la carte et dans task.md.\n",
            "plan.md" => "# Plan en 4 étapes\n\n1. Lire un lien Azure DevOps et en extraire l'organisation, le projet et l'identifiant.\n2. Appeler l'API pour lire le titre, la description et les critères du ticket.\n3. Créer la tâche avec ces champs, et garder le lien dans task.md.\n4. Ajouter un test avec un faux serveur Azure DevOps.\n",
            "ado_mapping.json" => "{\n  \"System.Title\": \"title\",\n  \"System.Description\": \"description\",\n  \"Microsoft.VSTS.Common.AcceptanceCriteria\": \"criteria\"\n}\n",
            "execution.diff" => "diff --git a/src/tickets/azure.rs b/src/tickets/azure.rs\n@@ -1,3 +1,45 @@\n(…)\n",
            other => return Err(ClientError::NotFound(other.to_owned())),
        }
        .to_owned())
    }

    fn scratchpad(&self, _execution: &ExecutionId) -> ClientResult<String> {
        Ok("dev-1 : le champ « titre » du ticket est gardé tel quel (demande de l'utilisateur).\ndev-2 : le mapping JSON est dans ado_mapping.json, les tests passent.\ndev-3 : terminé, rien à signaler.\nsuperviseur : en attente de dev-2 avant de lancer la review.\n".to_owned())
    }

    fn inbox(&self) -> ClientResult<Vec<Decision>> {
        Ok(self.lock().decisions.clone())
    }

    fn dismiss_alert(&self, alert: &RequestId) -> ClientResult<()> {
        let mut s = self.lock();
        s.decisions
            .retain(|d| !(&d.id == alert && matches!(d.body, DecisionBody::StuckAlert { .. })));
        s.changed();
        Ok(())
    }

    fn answer(&self, request: &RequestId, answer: AnswerRequest) -> ClientResult<()> {
        let mut s = self.lock();
        let pos = s
            .decisions
            .iter()
            .position(|d| &d.id == request)
            .ok_or_else(|| ClientError::NotFound(request.to_string()))?;
        let decision = s.decisions.remove(pos);
        if matches!(decision.body, DecisionBody::TaskProposal { .. }) {
            if let Answer::AcceptProposal(edits) = answer.answer {
                let id = TaskId::from(format!("t-new-{}", s.next_id));
                s.next_id += 1;
                let mut card = task(
                    id.as_str(),
                    decision.project.as_str(),
                    &edits.title,
                    "feature-standard",
                    None,
                    0,
                    None,
                    vec![],
                );
                card.orchestration = "feature-standard".into();
                s.details.insert(id, (edits.description, edits.criteria));
                s.tasks.push(card);
            }
            s.changed();
            return Ok(());
        }
        let card = s.task_mut(&decision.task)?;
        card.badges.retain(|b| {
            !matches!(
                b,
                Badge::PermissionAsked
                    | Badge::PlanToValidate
                    | Badge::Question
                    | Badge::StepFailed
            )
        });
        match answer.answer {
            Answer::Abort => card.status = Some(ExecutionStatus::Cancelled),
            Answer::PauseTask => card.status = Some(ExecutionStatus::Paused),
            Answer::Skip => {
                card.steps_done += 1;
                card.status = Some(ExecutionStatus::Running);
            }
            Answer::Approve
                if matches!(
                    decision.body,
                    DecisionBody::DiffReview { .. } | DecisionBody::PlanReview { .. }
                ) =>
            {
                card.steps_done += 1;
                card.status = Some(ExecutionStatus::Running);
            }
            Answer::RequestChanges => {
                card.steps_done = card.steps_done.saturating_sub(2).max(2);
                card.status = Some(ExecutionStatus::Running);
            }
            _ => card.status = Some(ExecutionStatus::Running),
        }
        // A workstream with nothing left to answer goes back to running (its pill follows).
        let task = decision.task.clone();
        let waits = s.decisions.iter().any(|d| d.task == task);
        if !waits
            && let Ok(ws) = s.workstream_mut(&task)
            && ws.end.is_none()
            && !ws.launch_pending
        {
            ws.family = honeypot_core::StateFamily::Runs;
        }
        s.changed();
        Ok(())
    }

    fn review(&self, task: &TaskId) -> ClientResult<ReviewView> {
        let s = self.lock();
        let card = s
            .tasks
            .iter()
            .find(|t| &t.id == task)
            .ok_or_else(|| ClientError::NotFound(task.to_string()))?;
        if card.status != Some(ExecutionStatus::WaitingReview) {
            return Err(ClientError::NotFound(format!("review of {task}")));
        }
        let with_verdict = s.with_verdict;
        Ok(ReviewView {
            task: task.clone(),
            execution: exec_id(task.as_str()),
            project: card.project.clone(),
            title: card.title.clone(),
            step: StepId::from("relecture-humaine"),
            step_index: 5,
            steps_total: 7,
            summary_md: "Le thème sombre couvre les 14 écrans du back-office. Les couleurs passent par des variables : un seul fichier change le thème.\n\n- Les contrastes passent le seuil d'accessibilité (4,5 pour 1).\n- Point ouvert : les graphiques gardent un fond blanc. L'agent propose une tâche à part.\n".into(),
            verdict: with_verdict.then(|| VerdictView {
                kind: VerdictKind::ChangesRequested,
                agent: "review-adverse".into(),
                points: vec![
                    "Le choix du thème n'est pas gardé après rechargement de la page.".into(),
                ],
                criteria: sample_verdict_criteria(),
            }),
            criteria: if with_verdict {
                sample_verdict_criteria()
            } else {
                vec![
                    "Tous les écrans du back-office suivent le thème.".to_owned(),
                    "Les contrastes passent 4,5 pour 1.".to_owned(),
                ]
                .into_iter()
                .map(|text| CriterionView { text, proof: Proof::ToVerify, checked: false, comment: None })
                .collect()
            },
            worktrees: vec![Worktree {
                repo: "back-office".into(),
                branch: Some("honeypot/theme-sombre".into()),
                path: "C:/Users/demo/HoneyPot/worktrees/theme-sombre".into(),
            }],
            rollback: Some(Checkpoint {
                id: "implementation".into(),
                label: CheckpointLabel::BeforeStep(StepId::from("implementation")),
                minutes_ago: 52,
            }),
            diff: theme_diff(),
        })
    }

    fn orchestrations(&self) -> ClientResult<Vec<OrchestrationSummary>> {
        // Every file of the demo root folder, projects included (the launch dialog's list).
        Ok(self.config_state().orchestration_summaries(None, true))
    }

    fn orchestrations_in(
        &self,
        project: Option<&ProjectId>,
    ) -> ClientResult<Vec<OrchestrationSummary>> {
        Ok(self.config_state().orchestration_summaries(project, false))
    }

    fn agents(&self, project: Option<&ProjectId>) -> ClientResult<Vec<AgentDetail>> {
        // The files of the demo root folder: what the agent editor writes is listed at once.
        Ok(self.config_state().agent_details(project))
    }

    fn reload_catalog(&self) -> ClientResult<()> {
        Ok(())
    }

    fn project_settings(&self, project: &ProjectId) -> ClientResult<ProjectSettings> {
        let agent = |name: &str, harness: &str, model: &str, permissions, scope| AgentSetting {
            name: name.into(),
            harness: harness.into(),
            model: model.into(),
            permissions,
            scope,
        };
        Ok(ProjectSettings {
            id: project.clone(),
            home: format!("~/HoneyPot/projects/{project}"),
            repos: vec![
                RepoSetting {
                    name: "honeypot-core".into(),
                    path: "~/code/honeypot-core".into(),
                    setup: "cargo fetch".into(),
                },
                RepoSetting {
                    name: "honeypot-ui".into(),
                    path: "~/code/honeypot-ui".into(),
                    setup: "cargo fetch".into(),
                },
            ],
            agents: vec![
                agent(
                    "analyste",
                    "Claude Code",
                    "opus",
                    PermissionProfile::ReadOnly,
                    Scope::Global,
                ),
                agent(
                    "superviseur",
                    "Claude Code",
                    "opus",
                    PermissionProfile::ReadPlusTools,
                    Scope::Global,
                ),
                agent(
                    "dev",
                    "Codex (ACP)",
                    "gpt-5",
                    PermissionProfile::WriteWorktree,
                    Scope::Project,
                ),
                agent(
                    "relecteur",
                    "Claude Code",
                    "opus",
                    PermissionProfile::ReadOnly,
                    Scope::Global,
                ),
                agent(
                    "chat",
                    "Claude Code",
                    "sonnet",
                    PermissionProfile::WriteHome,
                    Scope::Project,
                ),
            ],
        })
    }

    fn global_settings(&self) -> ClientResult<GlobalSettings> {
        Ok(super::settings::mock_settings())
    }

    fn save_global_settings(&self, settings: MachineSettings) -> ClientResult<GlobalSettings> {
        super::settings::mock_save(settings)
    }

    fn harness_health(&self) -> ClientResult<Vec<HarnessHealth>> {
        Ok(super::settings::mock_health())
    }

    fn concierge(&self) -> ClientResult<Option<super::concierge::ConciergeView>> {
        Ok(Some(self.lock().concierge.view.clone()))
    }

    fn request_digest(&self) -> ClientResult<()> {
        use super::concierge::{ConciergeStatus, Digest, MOCK_DIGEST_FRESH};
        let mut s = self.lock();
        let api = |code: &str| ClientError::Api {
            code: code.into(),
            message: code.into(),
        };
        let view = &mut s.concierge.view;
        match view.status {
            _ if !view.enabled || view.status == ConciergeStatus::Disabled => {
                return Err(api("concierge_disabled"));
            }
            ConciergeStatus::Running => return Err(api("concierge_busy")),
            ConciergeStatus::BudgetExhausted => return Err(api("concierge_budget_exhausted")),
            _ => {}
        }
        view.status = ConciergeStatus::Running;
        view.status_reason = None;
        view.wakeups_today += 1;
        s.changed();
        // The "model" answers a few seconds later.
        let state = Arc::clone(&self.state);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(4));
            let mut s = state.lock().expect("mock state");
            let view = &mut s.concierge.view;
            view.status = ConciergeStatus::Idle;
            view.last_digest = Some(Digest {
                text: MOCK_DIGEST_FRESH.to_owned(),
                published_at: Timestamp::now(),
                covers_since: view.last_digest.as_ref().map(|d| d.published_at),
                harness: view.agent.as_ref().map(|a| a.harness.clone()),
                model: view.agent.as_ref().and_then(|a| a.model.clone()),
            });
            s.changed();
        });
        Ok(())
    }

    fn create_concierge_agent(
        &self,
        draft: super::concierge::AgentDraft,
    ) -> ClientResult<super::concierge::ConciergeWrite> {
        use super::concierge::{ConciergeAgent, ConciergeStatus, ConciergeWrite, MOCK_AGENT_PATH};
        let mut s = self.lock();
        let view = &mut s.concierge.view;
        if view.agent_exists {
            return Err(ClientError::Api {
                code: "concierge_exists".into(),
                message: "exists".into(),
            });
        }
        view.agent_exists = true;
        view.agent_path = Some(MOCK_AGENT_PATH.into());
        view.agent = Some(ConciergeAgent {
            harness: draft.harness,
            model: draft.model.filter(|m| !m.trim().is_empty()),
            effort: draft.effort,
            fallback: None,
        });
        view.status = ConciergeStatus::Idle;
        s.concierge.settings.enabled = true;
        s.changed();
        Ok(ConciergeWrite::Saved)
    }

    fn update_concierge_agent(
        &self,
        patch: super::concierge::AgentPatch,
    ) -> ClientResult<super::concierge::ConciergeWrite> {
        let mut s = self.lock();
        let Some(agent) = s.concierge.view.agent.as_mut() else {
            return Err(ClientError::Api {
                code: "concierge_missing".into(),
                message: "missing".into(),
            });
        };
        if let Some(harness) = patch.harness {
            agent.harness = harness;
        }
        if let Some(model) = patch.model {
            agent.model = model;
        }
        if let Some(effort) = patch.effort {
            agent.effort = effort;
        }
        if let Some(fallback) = patch.fallback {
            agent.fallback = fallback;
        }
        s.changed();
        Ok(super::concierge::ConciergeWrite::Saved)
    }

    fn concierge_settings(&self) -> ClientResult<super::concierge::ConciergeSettings> {
        Ok(self.lock().concierge.settings.clone())
    }

    fn save_concierge_settings(
        &self,
        settings: super::concierge::ConciergeSettings,
    ) -> ClientResult<super::concierge::ConciergeSettings> {
        use super::concierge::ConciergeStatus;
        if let Err(code) = settings.validate() {
            return Err(ClientError::Api {
                code: code.into(),
                message: code.into(),
            });
        }
        let mut s = self.lock();
        let view = &mut s.concierge.view;
        view.enabled = settings.enabled;
        view.max_wakeups_per_day = settings.max_wakeups_per_day;
        view.status = match (settings.enabled, view.status) {
            (false, _) => ConciergeStatus::Disabled,
            (true, ConciergeStatus::Disabled) => ConciergeStatus::Idle,
            (true, other) => other,
        };
        let mut saved = settings;
        saved.digest_time = super::concierge::normalize_digest_time(&saved.digest_time)
            .unwrap_or(saved.digest_time);
        s.concierge.settings = saved.clone();
        s.changed();
        Ok(saved)
    }

    fn chats(&self, _project: &ProjectId) -> ClientResult<Vec<ChatSummary>> {
        Ok(self
            .lock()
            .chats
            .iter()
            .map(|c| c.summary.clone())
            .collect())
    }

    fn chat(&self, chat: &ChatId) -> ClientResult<ChatDetail> {
        self.lock()
            .chats
            .iter()
            .find(|c| &c.summary.id == chat)
            .cloned()
            .ok_or_else(|| ClientError::NotFound(chat.to_string()))
    }

    fn create_chat(&self, _project: &ProjectId, options: NewChat) -> ClientResult<ChatId> {
        let mut s = self.lock();
        let id = ChatId::from(format!("chat-new-{}", s.next_id));
        s.next_id += 1;
        // The demo project has a `chat` agent on claude · sonnet.
        let harness = options.harness.as_deref().unwrap_or("claude");
        let model = options
            .model
            .as_deref()
            .or(options.harness.is_none().then_some("sonnet"));
        s.chats.insert(
            0,
            ChatDetail {
                summary: ChatSummary {
                    id: id.clone(),
                    title: String::new(),
                    agent: api::harness_label(harness, model),
                    agent_def: "chat".into(),
                    minutes_ago: 0,
                },
                entries: Vec::new(),
                live: None,
                writing: None,
                home: "~/HoneyPot/projects/honeypot".into(),
                changed: Vec::new(),
            },
        );
        s.changed();
        Ok(id)
    }

    fn send_chat(&self, chat: &ChatId, message: OutgoingMessage) -> ClientResult<MessageDelivery> {
        let mut s = self.lock();
        let detail = s
            .chats
            .iter_mut()
            .find(|c| &c.summary.id == chat)
            .ok_or_else(|| ClientError::NotFound(chat.to_string()))?;
        if detail.summary.title.is_empty() {
            detail.summary.title = message.text.chars().take(48).collect();
        }
        converse(
            &mut detail.entries,
            &message,
            "(réponse simulée du faux agent)",
        );
        detail.live = Some(LiveSession {
            busy: false,
            accepts_images: true,
            queues_mid_turn: false,
        });
        detail.summary.minutes_ago = 0;
        s.changed();
        Ok(MessageDelivery::Immediate)
    }

    fn answer_chat(&self, chat: &ChatId, request: &RequestId, allow: bool) -> ClientResult<()> {
        let mut s = self.lock();
        let detail = s
            .chats
            .iter_mut()
            .find(|c| &c.summary.id == chat)
            .ok_or_else(|| ClientError::NotFound(chat.to_string()))?;
        for entry in &mut detail.entries {
            if let TranscriptItem::Permission {
                request: r,
                decision,
                answered_at,
                ..
            } = &mut entry.item
                && r == request
            {
                *answered_at = Some(Timestamp::now());
                *decision = Some(if allow {
                    honeypot_core::PermissionDecision::AllowOnce
                } else {
                    honeypot_core::PermissionDecision::Deny
                });
            }
        }
        s.changed();
        Ok(())
    }

    fn stop_chat(&self, chat: &ChatId) -> ClientResult<()> {
        let mut s = self.lock();
        let detail = s
            .chats
            .iter_mut()
            .find(|c| &c.summary.id == chat)
            .ok_or_else(|| ClientError::NotFound(chat.to_string()))?;
        detail.live = None;
        detail.writing = None;
        s.changed();
        Ok(())
    }

    /// The demo serves the same gradient for every image.
    fn attachment(&self, source: &AttachmentSource, file: &str) -> ClientResult<Vec<u8>> {
        if let AttachmentSource::Task(_, task) = source {
            return self
                .task_file(task, file)
                .ok_or_else(|| ClientError::NotFound(file.into()));
        }
        Ok(sample_png())
    }

    fn subscribe(&self) -> Receiver<ServiceEvent> {
        let (tx, rx) = channel();
        self.lock().subscribers.push(tx);
        rx
    }
}

// ---------------------------------------------------------------- sample data

#[allow(clippy::too_many_arguments)]
fn task(
    id: &str,
    project: &str,
    title: &str,
    orch: &str,
    status: Option<ExecutionStatus>,
    done: usize,
    human: Option<usize>,
    badges: Vec<Badge>,
) -> TaskCard {
    TaskCard {
        id: TaskId::from(id),
        project: ProjectId::from(project),
        project_name: mock_project_name(project),
        title: title.into(),
        orchestration: orch.into(),
        status,
        steps_total: if orch == "bugfix" { 5 } else { 7 },
        steps_done: done,
        human_step: human,
        current_step: None,
        minutes: None,
        badges,
        ticket: None,
        depends_on: Vec::new(),
        depends_on_title: None,
        activity: TaskActivity::default(),
        parent: None,
        workstreams: None,
    }
}

/// Demo times of a task: its current step (1-based) started `step_min` minutes ago, its last
/// journal event `quiet_s` seconds ago, its execution `total_min` minutes ago.
fn activity(step: usize, step_min: i64, quiet_s: i64, total_min: i64) -> TaskActivity {
    TaskActivity {
        step_number: Some(step),
        step_started_at: Some(mock_ago(step_min * 60)),
        last_event_at: Some(mock_ago(quiet_s)),
        started_at: Some(mock_ago(total_min * 60)),
        ..Default::default()
    }
}

fn sample_tasks() -> Vec<TaskCard> {
    use ExecutionStatus::*;
    let mut codex = task(
        "t-codex",
        "honeypot",
        "Connecteur Codex en ACP",
        "feature-standard",
        None,
        0,
        None,
        vec![Badge::BlockedBy(1)],
    );
    codex.depends_on = vec![TaskId::from("t-quota")];
    codex.depends_on_title = Some("Quota Claude dans la barre".into());
    let mut azure = task(
        "t-azure",
        "honeypot",
        "Import des tickets Azure DevOps",
        "feature-standard",
        Some(Running),
        2,
        Some(4),
        vec![Badge::Agents(4), Badge::Minutes(18)],
    );
    azure.ticket = Some("AB#4812".into());
    azure.current_step = Some("implementation".into());
    azure.minutes = Some(18);
    let mut quota = task(
        "t-quota",
        "honeypot",
        "Quota Claude dans la barre",
        "feature-standard",
        Some(Running),
        3,
        Some(4),
        vec![Badge::InReviewStep],
    );
    quota.current_step = Some("review".into());
    quota.minutes = Some(4);
    let mut dates = task(
        "t-dates",
        "api-events",
        "Migrer l'API dates",
        "feature-standard",
        Some(WaitingAnswer),
        2,
        Some(4),
        vec![Badge::PermissionAsked],
    );
    dates.current_step = Some("implementation".into());
    let mut schema = task(
        "t-schema",
        "honeypot",
        "Schéma JSON des orchestrations",
        "feature-standard",
        Some(WaitingAnswer),
        1,
        Some(1),
        vec![Badge::PlanToValidate],
    );
    schema.current_step = Some("validation-plan".into());
    let mut csv = task(
        "t-csv",
        "inwink-front",
        "Export CSV des inscrits",
        "bugfix",
        Some(WaitingAnswer),
        1,
        Some(3),
        vec![Badge::Question],
    );
    csv.current_step = Some("corriger".into());
    let mut cache = task(
        "t-cache",
        "honeypot",
        "Vider le cache des projections",
        "bugfix",
        Some(WaitingAnswer),
        2,
        Some(3),
        vec![Badge::StepFailed],
    );
    cache.current_step = Some("tests".into());
    let mut perf = task(
        "t-perf",
        "honeypot",
        "Accélérer le chargement du kanban",
        "feature-standard",
        Some(Failed),
        3,
        None,
        vec![Badge::StepFailed],
    );
    perf.minutes = Some(26);
    let mut sync = task(
        "t-sync",
        "api-events",
        "Synchroniser les tickets Jira",
        "bugfix",
        Some(Interrupted),
        2,
        None,
        vec![],
    );
    sync.minutes = Some(14);
    let mut docs = task(
        "t-docs",
        "honeypot",
        "Documenter l'API v1",
        "feature-standard",
        Some(PausedQuota),
        2,
        None,
        vec![],
    );
    docs.minutes = Some(9);
    let theme = task(
        "t-theme",
        "inwink-front",
        "Thème sombre du back-office",
        "feature-standard",
        Some(WaitingReview),
        4,
        Some(4),
        vec![Badge::Files(14)],
    );
    // Waits for a free Claude slot: the harness runs its 4 agents already.
    let mut lint = task(
        "t-lint",
        "honeypot",
        "Règles clippy du workspace",
        "feature-standard",
        Some(Queued),
        0,
        None,
        vec![],
    );
    lint.activity.waiting_slot = Some("claude".into());
    // Started, but its next agents wait for a Codex slot.
    let mut i18n = task(
        "t-mails",
        "inwink-front",
        "Traduire les e-mails d'inscription",
        "bugfix",
        Some(Running),
        1,
        None,
        vec![],
    );
    i18n.current_step = Some("corriger".into());
    i18n.activity.waiting_slot = Some("codex".into());
    let mut tasks = vec![
        codex,
        task(
            "t-trans",
            "honeypot",
            "Bouton Transformer en test",
            "feature-standard",
            None,
            0,
            None,
            vec![Badge::Scheduled(
                api::parse_local_time("2026-12-02 09:00", Timestamp::now())
                    .unwrap_or(Timestamp::UNIX_EPOCH),
            )],
        ),
        task(
            "t-sort",
            "inwink-front",
            "Corriger le tri des sessions",
            "bugfix",
            None,
            0,
            None,
            vec![],
        ),
        azure,
        quota,
        lint,
        i18n,
        dates,
        schema,
        csv,
        cache,
        theme,
        perf,
        sync,
        docs,
        task(
            "t-journal",
            "honeypot",
            "Journal JSONL versionné",
            "feature-standard",
            Some(Succeeded),
            7,
            None,
            vec![Badge::PullRequest {
                number: 41,
                merged: true,
            }],
        ),
        task(
            "t-webhook",
            "api-events",
            "Webhook d'inscription",
            "bugfix",
            Some(Succeeded),
            5,
            None,
            vec![Badge::PullRequest {
                number: 208,
                merged: false,
            }],
        ),
    ];
    tasks.extend(workstreams::sample_tasks());
    // Demo times: (current step, its start in min, last sign of life in s, start in min).
    for card in &mut tasks {
        let slot = card.activity.waiting_slot.take();
        card.activity = match card.id.as_str() {
            "t-azure" => activity(3, 18, 20, 41),
            // Quiet for 9 minutes: the Home says so.
            "t-quota" => activity(4, 12, 9 * 60, 35),
            "t-lint" => activity(1, 3, 3 * 60, 3),
            "t-mails" => activity(2, 6, 6 * 60, 15),
            "t-dates" => activity(3, 9, 2 * 60, 30),
            "t-schema" => activity(2, 8, 8 * 60, 14),
            "t-csv" => activity(2, 12, 6 * 60, 20),
            "t-cache" => activity(3, 15, 11 * 60, 33),
            "t-theme" => activity(5, 25, 25 * 60, 70),
            "t-perf" => activity(4, 30, 52 * 60, 64),
            "t-sync" => activity(3, 20, 95 * 60, 110),
            "t-docs" => activity(3, 9, 16 * 60, 40),
            "t-journal" => activity(7, 50, 48 * 60, 120),
            "t-webhook" => activity(5, 30, 25 * 60, 75),
            workstreams::PARENT => activity(2, 14, 40, 26),
            workstreams::SITE => activity(3, 9, 5 * 60, 22),
            "t-front-widget" => activity(5, 20, 40 * 60, 60),
            _ => TaskActivity::default(),
        };
        card.activity.waiting_slot = slot;
        if card.status.is_some() {
            card.activity.execution = Some(exec_id(card.id.as_str()));
        }
        if let Some(status) = card.status {
            card.activity.reason = demo_reason(&exec_id(card.id.as_str()), status);
        }
    }
    tasks
}

fn sample_decisions() -> Vec<Decision> {
    let d = |id: &str,
             task: &str,
             title: &str,
             project: &str,
             step: &str,
             minutes_ago: u32,
             body: DecisionBody| Decision {
        id: RequestId::from(id),
        execution: exec_id(task),
        task: TaskId::from(task),
        task_title: title.into(),
        project: ProjectId::from(project),
        project_name: match project {
            "api-events" => "API Événements".into(),
            "inwink-front" => "Inwink Front".into(),
            "honeypot" => "HoneyPot".into(),
            other => other.into(),
        },
        step: StepId::from(step),
        minutes_ago,
        body,
        link: None,
        overdue: false,
    };
    let mut decisions = vec![
        d(
            "req-perm",
            "t-dates",
            "Migrer l'API dates",
            "api-events",
            "implementation",
            2,
            DecisionBody::Permission {
                agent: "dev-2".into(),
                command: "psql $DATABASE_URL -f migrations/0042_dates_utc.sql".into(),
                reason: "La migration change le type de 3 colonnes de dates. Je dois l'appliquer à la base de test pour lancer les tests.".into(),
                tool: "Bash".into(),
                input: serde_json::json!({
                    "command": "psql $DATABASE_URL -f migrations/0042_dates_utc.sql",
                    "description": "La migration change le type de 3 colonnes de dates. Je dois l'appliquer à la base de test pour lancer les tests.",
                }),
            },
        ),
        d(
            "req-question",
            "t-csv",
            "Export CSV des inscrits",
            "inwink-front",
            "corriger",
            6,
            DecisionBody::Question {
                text: "L'export CSV doit-il garder les dates en heure de Paris, ou passer en UTC (l'heure universelle, sans décalage) ? Les deux formats existent déjà dans le code.".into(),
                options: vec!["Heure de Paris".into(), "UTC".into()],
            },
        ),
        d(
            "req-failure",
            "t-cache",
            "Vider le cache des projections",
            "honeypot",
            "tests",
            11,
            DecisionBody::StepFailure {
                agent: None,
                error: "cargo test projection:: → 2 échecs\n  projection::rebuild_after_clear ... FAILED\n  projection::keeps_order ... FAILED".into(),
            },
        ),
        d(
            "req-plan",
            "t-schema",
            "Schéma JSON des orchestrations",
            "honeypot",
            "validation-plan",
            8,
            DecisionBody::PlanReview {
                plan_file: "plan.md".into(),
                author: "analyste".into(),
                title: "Plan en 4 étapes".into(),
                steps: vec![
                    "Lire un lien Azure DevOps et en extraire l'organisation, le projet et l'identifiant.".into(),
                    "Appeler l'API pour lire le titre, la description et les critères du ticket.".into(),
                    "Créer la tâche avec ces champs, et garder le lien dans task.md.".into(),
                    "Ajouter un test avec un faux serveur Azure DevOps.".into(),
                ],
                criteria: vec![
                    "Coller un lien de ticket crée une tâche avec ce lien.".into(),
                    "Le lien est visible sur la carte et dans task.md.".into(),
                    "Les anciens journaux se relisent sans erreur.".into(),
                ],
            },
        ),
        d(
            "req-diff",
            "t-theme",
            "Thème sombre du back-office",
            "inwink-front",
            "relecture-humaine",
            25,
            DecisionBody::DiffReview {
                summary: "Le thème sombre couvre les 14 écrans du back-office. Les contrastes passent le seuil d'accessibilité. Un point reste ouvert : les graphiques gardent un fond blanc.".into(),
                files: 14,
            },
        ),
        d(
            "prop-charts",
            "t-theme",
            "Thème sombre du back-office",
            "inwink-front",
            "implementation",
            40,
            DecisionBody::TaskProposal {
                title: "Adapter les graphiques au thème sombre".into(),
                description: "Les graphiques gardent un fond blanc en thème sombre. Ils sont dessinés par une bibliothèque à part : il faut lui passer les couleurs du thème.".into(),
                criteria: vec![
                    "Les graphiques suivent le thème choisi.".into(),
                    "Aucun fond blanc ne reste en thème sombre.".into(),
                ],
                proposed_by: "dev-1".into(),
            },
        ),
        d(
            "prop-dead-code",
            "t-dates",
            "Migrer l'API dates",
            "api-events",
            "implementation",
            95,
            DecisionBody::TaskProposal {
                title: "Supprimer l'ancien format de date".into(),
                description: String::new(),
                criteria: vec![],
                proposed_by: "reviewer".into(),
            },
        ),
    ];
    decisions.extend(workstreams::sample_decisions());
    // A diff review left waiting for hours: the card says "overdue".
    if let Some(late) = decisions.iter_mut().find(|d| d.id.as_str() == "req-diff") {
        late.minutes_ago = 5 * 60 + 10;
        late.overdue = true;
    }
    // Stuck tasks (one per stall rule) come first.
    let stuck = |id: &str,
                 task: &str,
                 title: &str,
                 project: &str,
                 step: &str,
                 agent: Option<&str>,
                 minutes_ago: u32,
                 rule: StallRule,
                 details: StallDetails| Decision {
        id: RequestId::from(id),
        execution: exec_id(task),
        task: TaskId::from(task),
        task_title: title.into(),
        project: ProjectId::from(project),
        project_name: match project {
            "inwink-front" => "Inwink Front".into(),
            "honeypot" => "HoneyPot".into(),
            other => other.into(),
        },
        step: StepId::from(step),
        minutes_ago,
        body: DecisionBody::StuckAlert {
            rule,
            agent: agent.map(str::to_owned),
            details,
        },
        link: None,
        overdue: false,
    };
    let mut alerts = vec![
        stuck(
            "alert-quota",
            "t-quota",
            "Quota Claude dans la barre",
            "honeypot",
            "review",
            Some("reviewer"),
            25,
            StallRule::NoProgress,
            StallDetails {
                minutes: Some(25),
                ..StallDetails::default()
            },
        ),
        stuck(
            "alert-azure",
            "t-azure",
            "Import des tickets Azure DevOps",
            "honeypot",
            "implementation",
            Some("dev-1"),
            14,
            StallRule::RepeatedError,
            StallDetails {
                count: Some(4),
                error: Some(
                    "cargo test azure::parses_work_item ... FAILED: expected field `fields.System.Title`"
                        .into(),
                ),
                ..StallDetails::default()
            },
        ),
        stuck(
            "alert-theme",
            "t-theme",
            "Thème sombre du back-office",
            "inwink-front",
            "relecture-auto",
            None,
            3,
            StallRule::LoopNearMax,
            StallDetails {
                iteration: Some(3),
                max_iterations: Some(3),
                ..StallDetails::default()
            },
        ),
    ];
    alerts.append(&mut decisions);
    alerts
}

fn sample_verdict_criteria() -> Vec<CriterionView> {
    let who = || "review-adverse".to_owned();
    vec![
        CriterionView {
            text: "Tous les écrans du back-office suivent le thème.".into(),
            proof: Proof::VerifiedBy(who()),
            checked: true,
            comment: Some("Les 14 écrans ont été parcourus.".into()),
        },
        CriterionView {
            text: "Les contrastes passent 4,5 pour 1.".into(),
            proof: Proof::AutoTest("theme.spec.ts".into()),
            checked: true,
            comment: None,
        },
        CriterionView {
            text: "Le choix du thème est gardé après rechargement.".into(),
            proof: Proof::NotMet(who()),
            checked: false,
            comment: Some("Le thème revient au clair après F5.".into()),
        },
    ]
}

fn os(id: &str, kind: StepKind, detail: &str) -> OrchStep {
    OrchStep {
        id: id.into(),
        kind,
        detail: detail.into(),
    }
}

fn sample_orchestrations() -> Vec<OrchestrationSummary> {
    use StepKind::*;
    vec![
        OrchestrationSummary {
            id: "feature-standard".into(),
            scope: Scope::Global,
            file: "orchestrations/feature-standard.yaml".into(),
            description: "Pour une nouvelle fonction : on écrit la spec, tu valides le plan, plusieurs agents codent, un relecteur cherche les failles, tu relis, puis PR.".into(),
            steps: vec![
                os("spec", Agent, "analyste"),
                os("validation-plan", HumanGate, "review"),
                os("implementation", Supervised, "3 agents"),
                os("review", Loop, "max 3"),
                os("relecture-humaine", HumanGate, "review"),
                os("push", Action, "git.push"),
                os("pr", Action, "pr.create"),
            ],
            yaml: "name: feature-standard\nsteps:\n  - id: spec\n    type: agent\n    agent: analyste\n    outputs: [plan.md]\n  - id: validation-plan\n    type: human_gate\n    kind: review\n    show: [plan.md]\n    on_reject: { goto: spec }\n  - id: implementation\n    type: supervised\n    supervisor: superviseur\n    workers: { count: 3, agent: dev }\n    on_error: ask_human\n  - id: review\n    type: loop\n    max_iterations: 3\n    until: { artifact: { name: review, field: verdict, equals: ok } }\n  - id: relecture-humaine\n    type: human_gate\n    kind: review\n    show: [summary.md, execution.diff]\n    on_reject: { goto: implementation, rollback: true }\n  - id: push\n    type: action\n    run: git.push\n  - id: pr\n    type: action\n    run: pr.create".into(),
            valid: true,
        },
        OrchestrationSummary {
            id: "bugfix".into(),
            scope: Scope::Global,
            file: "orchestrations/bugfix.yaml".into(),
            description: "Pour un bug : un agent le reproduit avec un test, le corrige, puis tu relis.".into(),
            steps: vec![
                os("reproduire", Agent, "dev"),
                os("corriger", Agent, "dev"),
                os("tests", Action, "project.test"),
                os("relecture-humaine", HumanGate, "review"),
                os("pr", Action, "pr.create"),
            ],
            yaml: "name: bugfix\nsteps:\n  - id: reproduire\n    type: agent\n    agent: dev\n    prompt: Écris un test qui échoue à cause du bug.\n  - id: corriger\n    type: agent\n    agent: dev\n  - id: tests\n    type: action\n    run: project.test\n    on_error: { retry: 2 }\n  - id: relecture-humaine\n    type: human_gate\n    kind: review\n  - id: pr\n    type: action\n    run: pr.create".into(),
            valid: true,
        },
        OrchestrationSummary {
            id: "exploration".into(),
            scope: Scope::Project,
            file: ".honeypot/orchestrations/exploration.yaml".into(),
            description: "Pour une question : un agent cherche, un rapporteur écrit un rapport. Le code ne change pas.".into(),
            steps: vec![os("recherche", Agent, "chercheur"), os("rapport", Agent, "rapporteur"), os("lecture", HumanGate, "question")],
            yaml: "name: exploration\nsteps:\n  - id: recherche\n    type: agent\n    agent: chercheur\n    permissions: read_only\n  - id: rapport\n    type: agent\n    agent: rapporteur\n    outputs: [summary.md]\n  - id: lecture\n    type: human_gate\n    kind: question".into(),
            valid: true,
        },
        OrchestrationSummary {
            id: "surveiller-ci".into(),
            scope: Scope::Project,
            file: ".honeypot/orchestrations/surveiller-ci.yaml".into(),
            description: "Après une PR : HoneyPot surveille la CI et lance un agent pour corriger si elle échoue.".into(),
            steps: vec![os("attendre-ci", Action, "ci.wait"), os("corriger-ci", Loop, "max 3"), os("prévenir", HumanGate, "question")],
            yaml: "name: surveiller-ci\nsteps:\n  - id: attendre-ci\n    type: action\n    run: ci.wait\n    outputs: [ci_logs]\n  - id: corriger-ci\n    type: loop\n    max_iterations: 3\n    until: { artifact: { name: ci_logs, field: status, equals: success } }\n  - id: prévenir\n    type: human_gate\n    kind: question".into(),
            valid: true,
        },
    ]
}

fn azure_steps() -> Vec<StepView> {
    use StepKind::*;
    use StepState::*;
    // Started and ended, in minutes before the demo's "now".
    let s = |id: &str, kind, state, detail: &str, times: (Option<i64>, Option<i64>)| StepView {
        id: StepId::from(id),
        kind,
        state,
        detail: detail.into(),
        started_at: times.0.map(|m| mock_ago(m * 60)),
        ended_at: times.1.map(|m| mock_ago(m * 60)),
    };
    let none = (None, None);
    vec![
        s(
            "spec",
            Agent,
            Succeeded,
            "Codex gpt-5",
            (Some(24), Some(20)),
        ),
        s(
            "validation-plan",
            HumanGate,
            Succeeded,
            "",
            (Some(20), Some(18)),
        ),
        s(
            "implementation",
            Supervised,
            Running,
            "3 agents",
            (Some(18), None),
        ),
        s("review", Loop, Queued, "review-adverse · 0/3", none),
        s("relecture-humaine", HumanGate, Queued, "relecture", none),
        s("push", Action, Queued, "git.push", none),
        s("pr", Action, Queued, "pr.create", none),
    ]
}

fn azure_lanes() -> Vec<LaneView> {
    use BlockKind::*;
    let lane = |name: &str, harness: &str, blocks: &[(BlockKind, u8)], status| LaneView {
        name: name.into(),
        harness: harness.into(),
        blocks: blocks.to_vec(),
        // Seconds since its last event: dev-2 is silent for long (its tests run).
        last_activity: Some(mock_ago(match name {
            "superviseur" => 40,
            "dev-1" => 12,
            "dev-2" => 7 * 60 + 5,
            _ => 6 * 60,
        })),
        status,
    };
    vec![
        lane(
            "superviseur",
            "claude · opus",
            &[
                (Read, 2),
                (Mcp, 1),
                (Idle, 3),
                (Mcp, 1),
                (Idle, 4),
                (Mcp, 1),
            ],
            LaneStatus::WaitingFor("dev-2".into()),
        ),
        lane(
            "dev-1",
            "claude · sonnet",
            &[
                (Read, 3),
                (Write, 2),
                (Command, 1),
                (Write, 3),
                (Read, 1),
                (Write, 2),
            ],
            LaneStatus::Writing,
        ),
        lane(
            "dev-2",
            "codex",
            &[(Read, 2), (Write, 3), (Command, 2), (Command, 1), (Mcp, 1)],
            LaneStatus::RunningTests,
        ),
        lane(
            "dev-3",
            "codex",
            &[(Read, 4), (Write, 1), (Mcp, 1), (Idle, 5)],
            LaneStatus::Finished,
        ),
    ]
}

/// Steps of any other task, derived from its orchestration and progress.
fn derived_steps(
    orch: &OrchestrationSummary,
    done: usize,
    status: ExecutionStatus,
) -> Vec<StepView> {
    orch.steps
        .iter()
        .enumerate()
        .map(|(i, st)| {
            let state = if i < done || status == ExecutionStatus::Succeeded {
                StepState::Succeeded
            } else if i == done {
                match status {
                    ExecutionStatus::Running => StepState::Running,
                    ExecutionStatus::WaitingAnswer | ExecutionStatus::WaitingReview => {
                        StepState::WaitingHuman
                    }
                    ExecutionStatus::Failed | ExecutionStatus::Cancelled => StepState::Failed,
                    _ => StepState::Queued,
                }
            } else {
                StepState::Queued
            };
            // Done steps end 7 min apart, the last one 3 min ago; the current one started then.
            let finished = if status == ExecutionStatus::Succeeded {
                orch.steps.len()
            } else {
                done
            };
            let minutes = |m: usize| Some(mock_ago(m as i64 * 60));
            let (started_at, ended_at) = match state {
                StepState::Succeeded => {
                    let end = 3 + 7 * finished.saturating_sub(i + 1);
                    (minutes(end + 3 + (i % 3) * 2), minutes(end))
                }
                StepState::Running | StepState::WaitingHuman => (minutes(3), None),
                StepState::Failed => (minutes(3), minutes(1)),
                _ => (None, None),
            };
            StepView {
                id: StepId::from(st.id.as_str()),
                kind: st.kind,
                state,
                detail: st.detail.clone(),
                started_at,
                ended_at,
            }
        })
        .collect()
}

fn clock(n: usize) -> String {
    let minutes = 14 * 60 + 2 + n / 3;
    format!("{:02}:{:02}", (minutes / 60) % 24, minutes % 60)
}

fn sample_log() -> Vec<LogEntry> {
    // One line: time, kind, text, step, agent, fact.
    let e = |time: &str, kind, text: &str, step: &str, agent: &str, fact: LogFact| LogEntry {
        time: time.into(),
        kind,
        text: text.into(),
        step: (!step.is_empty()).then(|| step.to_owned()),
        agent: (!agent.is_empty()).then(|| agent.to_owned()),
        fact,
    };
    let wrote = |path: &str| LogFact::Wrote(path.to_owned());
    let ran = |cmd: &str| LogFact::Ran(cmd.to_owned());
    use LogKind::*;
    let mut log = vec![
        e("13:40", Read, "docs/SPEC.md", "spec", "spec", LogFact::None),
        e(
            "13:41",
            Read,
            "src/tickets/mod.rs",
            "spec",
            "spec",
            LogFact::None,
        ),
        e(
            "13:43",
            Write,
            "write_artifact plan.md",
            "spec",
            "spec",
            LogFact::Artifact("plan.md".into()),
        ),
        e(
            "13:44",
            Event,
            "spec → terminée",
            "spec",
            "",
            LogFact::StepSucceeded,
        ),
        e(
            "13:45",
            Event,
            "validation-plan ? Valide le plan d'import",
            "validation-plan",
            "",
            LogFact::Review,
        ),
        e(
            "13:47",
            You,
            "Approuvé",
            "validation-plan",
            "",
            LogFact::Answered,
        ),
        e(
            "13:47",
            Event,
            "validation-plan → terminée",
            "validation-plan",
            "",
            LogFact::StepSucceeded,
        ),
        e(
            "13:48",
            Event,
            "point de reprise avant implementation",
            "implementation",
            "",
            LogFact::Checkpoint,
        ),
        e(
            "14:02",
            Read,
            "src/tickets/azure.rs",
            "implementation",
            "dev-1",
            LogFact::None,
        ),
        e(
            "14:03",
            Write,
            "src/tickets/azure.rs  +42 −3",
            "implementation",
            "dev-1",
            wrote("src/tickets/azure.rs"),
        ),
        e(
            "14:03",
            Command,
            "cargo test tickets::",
            "implementation",
            "dev-2",
            ran("cargo test tickets::"),
        ),
        e(
            "14:03",
            Command,
            "→ test result: ok. 11 passed; 0 failed",
            "implementation",
            "dev-2",
            LogFact::Tests {
                passed: 11,
                failed: 0,
            },
        ),
        e(
            "14:04",
            Mcp,
            "write_artifact ado_mapping.json",
            "implementation",
            "superviseur",
            LogFact::Artifact("ado_mapping.json".into()),
        ),
        e(
            "14:05",
            You,
            "« Garde le titre du ticket tel quel. »",
            "implementation",
            "",
            LogFact::Instruction,
        ),
        e(
            "14:05",
            Write,
            "src/tickets/mapping.rs  +18 −6",
            "implementation",
            "dev-1",
            wrote("src/tickets/mapping.rs"),
        ),
        e(
            "14:05",
            Event,
            "? Bash  psql $DATABASE_URL -f migrations/0042.sql",
            "implementation",
            "dev-2",
            LogFact::Permission,
        ),
        e(
            "14:06",
            Command,
            "→ error: could not compile `honeypot-store`",
            "implementation",
            "dev-3",
            LogFact::Error,
        ),
    ];
    // A long history, to exercise the virtualized list and "Copy all".
    log.extend((0..1500).map(synth_log_entry));
    log
}

fn synth_log_entry(n: usize) -> LogEntry {
    const FILES: &[&str] = &[
        "src/tickets/azure.rs",
        "src/tickets/mapping.rs",
        "src/engine/scheduler.rs",
        "src/store/jsonl.rs",
        "crates/honeypot-service/src/api.rs",
    ];
    const COMMANDS: &[&str] = &[
        "cargo test tickets::  →  11 réussis",
        "cargo clippy --all-targets  →  0 avertissement",
        "cargo fmt --check  →  ok",
        "git status --short  →  3 fichiers modifiés",
    ];
    const TOOLS: &[&str] = &[
        "write_artifact ado_mapping.json",
        "send_message superviseur",
        "list_artifacts",
    ];
    const AGENTS: &[&str] = &["dev-1", "dev-2", "dev-1", "superviseur", "dev-3"];
    let file = FILES[n % FILES.len()];
    let (kind, text, fact) = match n % 7 {
        0 | 1 | 4 => (LogKind::Read, file.to_owned(), LogFact::None),
        2 | 5 => (
            LogKind::Write,
            format!("{file}  +{} −{}", 3 + n % 17, n % 5),
            LogFact::Wrote(file.to_owned()),
        ),
        3 => {
            let command = COMMANDS[(n / 7) % COMMANDS.len()];
            (
                LogKind::Command,
                command.to_owned(),
                LogFact::Ran(command.to_owned()),
            )
        }
        _ => (
            LogKind::Mcp,
            TOOLS[(n / 7) % TOOLS.len()].to_owned(),
            LogFact::None,
        ),
    };
    let agent = if kind == LogKind::Mcp {
        "superviseur"
    } else {
        AGENTS[n % AGENTS.len()]
    };
    LogEntry {
        time: clock(n + 6),
        kind,
        text,
        step: Some("implementation".into()),
        agent: Some(agent.into()),
        fact,
    }
}

fn sample_diff(path: &str, added: u32, removed: u32) -> DiffFile {
    let mut lines = vec![DiffLine {
        kind: DiffKind::Hunk,
        old_no: None,
        new_no: None,
        text: format!("@@ -10,{} +10,{} @@", removed + 6, added + 6),
    }];
    let (mut old, mut new) = (10u32, 10u32);
    let mut push = |kind, text: String, lines: &mut Vec<DiffLine>| {
        let (o, n) = match kind {
            DiffKind::Context => {
                old += 1;
                new += 1;
                (Some(old - 1), Some(new - 1))
            }
            DiffKind::Added => {
                new += 1;
                (None, Some(new - 1))
            }
            _ => {
                old += 1;
                (Some(old - 1), None)
            }
        };
        lines.push(DiffLine {
            kind,
            old_no: o,
            new_no: n,
            text,
        });
    };
    for i in 0..3 {
        push(
            DiffKind::Context,
            format!("    // context line {i}"),
            &mut lines,
        );
    }
    for i in 0..removed {
        push(
            DiffKind::Removed,
            format!("    let old_value_{i} = legacy_call({i});"),
            &mut lines,
        );
    }
    for i in 0..added {
        push(
            DiffKind::Added,
            format!("    let value_{i} = ticket.field(\"System.Field{i}\")?;"),
            &mut lines,
        );
    }
    for i in 3..6 {
        push(
            DiffKind::Context,
            format!("    // context line {i}"),
            &mut lines,
        );
    }
    DiffFile {
        path: path.into(),
        added,
        removed,
        lines,
    }
}

fn theme_diff() -> DiffData {
    let l = |kind, old_no, new_no, text: &str| DiffLine {
        kind,
        old_no,
        new_no,
        text: text.into(),
    };
    let tokens = DiffFile {
        path: "src/theme/tokens.css".into(),
        added: 11,
        removed: 2,
        lines: vec![
            l(DiffKind::Hunk, None, None, "@@ -8,5 +8,14 @@"),
            l(DiffKind::Context, Some(8), Some(8), ":root {"),
            l(DiffKind::Removed, Some(9), None, "  --bg: #ffffff;"),
            l(DiffKind::Removed, Some(10), None, "  --text: #1a1a1a;"),
            l(DiffKind::Added, None, Some(9), "  --bg: var(--surface-0);"),
            l(DiffKind::Added, None, Some(10), "  --text: var(--ink-0);"),
            l(DiffKind::Context, Some(11), Some(11), "  --radius: 8px;"),
            l(DiffKind::Context, Some(12), Some(12), "}"),
            l(DiffKind::Added, None, Some(13), ""),
            l(DiffKind::Added, None, Some(14), "[data-theme=\"dark\"] {"),
            l(DiffKind::Added, None, Some(15), "  --surface-0: #15161a;"),
            l(DiffKind::Added, None, Some(16), "  --ink-0: #ececef;"),
            l(DiffKind::Added, None, Some(17), "  --focus: #8ab4ff;"),
            l(DiffKind::Added, None, Some(18), "}"),
        ],
    };
    let mut files = vec![tokens];
    for (path, add, del) in [
        ("src/theme/dark.css", 40, 0),
        ("src/layout/Sidebar.tsx", 22, 18),
        ("src/layout/Topbar.tsx", 18, 14),
        ("src/pages/Events.tsx", 31, 27),
        ("src/pages/Attendees.tsx", 29, 25),
        ("src/components/Table.tsx", 44, 30),
        ("src/components/Modal.tsx", 16, 9),
        ("src/settings/Theme.tsx", 58, 0),
        ("tests/theme.spec.ts", 72, 0),
    ] {
        files.push(sample_diff(path, add, del));
    }
    DiffData { files }
}

/// A transcript entry of the demo (sequence numbers follow the vector).
fn entry(entries: &[TranscriptEntry], item: TranscriptItem) -> TranscriptEntry {
    TranscriptEntry {
        seq: entries.len() as u64 + 1,
        ts: jiff::Timestamp::now(),
        item,
    }
}

fn say(entries: &mut Vec<TranscriptEntry>, item: TranscriptItem) {
    let e = entry(entries, item);
    entries.push(e);
}

fn tool(entries: &mut Vec<TranscriptEntry>, tool: &str, input: serde_json::Value) {
    say(
        entries,
        TranscriptItem::ToolCall {
            call_id: None,
            tool: tool.into(),
            input,
            output: None,
            is_error: false,
        },
    );
}

/// The human writes, the fake agent answers and ends its turn.
fn converse(entries: &mut Vec<TranscriptEntry>, message: &OutgoingMessage, answer: &str) {
    let id = format!("m{}", entries.len() + 1);
    let attachments = message
        .images
        .iter()
        .enumerate()
        .map(|(n, image)| honeypot_core::Attachment {
            id: format!("{id}-{n}"),
            media_type: image.media_type.clone(),
            size: image.bytes.len() as u64,
            file: image.name.clone(),
        })
        .collect();
    say(
        entries,
        TranscriptItem::HumanMessage {
            id,
            text: message.text.clone(),
            attachments,
            delivery: MessageDelivery::Immediate,
            delivered: true,
        },
    );
    say(
        entries,
        TranscriptItem::AgentMessage {
            text: answer.into(),
        },
    );
    say(entries, TranscriptItem::TurnCompleted);
}

fn human(entries: &mut Vec<TranscriptEntry>, text: &str) {
    human_with_images(entries, text, &[]);
}

/// A human message with images; the demo serves [`sample_png`] for any image file.
fn human_with_images(entries: &mut Vec<TranscriptEntry>, text: &str, files: &[&str]) {
    let id = format!("m{}", entries.len() + 1);
    let attachments = files
        .iter()
        .enumerate()
        .map(|(n, file)| honeypot_core::Attachment {
            id: format!("{id}-{n}"),
            media_type: "image/png".into(),
            size: 0,
            file: (*file).into(),
        })
        .collect();
    say(
        entries,
        TranscriptItem::HumanMessage {
            id,
            text: text.into(),
            attachments,
            delivery: MessageDelivery::Immediate,
            delivered: true,
        },
    );
}

/// A 96x64 gradient PNG, written by hand (stored deflate blocks), for the demo thumbnails.
fn sample_png() -> Vec<u8> {
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = !0u32;
        for byte in bytes {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend((data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend(data);
        out.extend(&body);
        out.extend(crc32(&body).to_be_bytes());
    }
    const W: usize = 96;
    const H: usize = 64;
    let mut raw = Vec::new();
    for y in 0..H {
        raw.push(0); // filter: none
        for x in 0..W {
            raw.extend([(x * 255 / W) as u8, (y * 255 / H) as u8, 160]);
        }
    }
    // zlib stream: header, stored blocks of at most 65535 bytes, Adler-32.
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (n, block) in blocks.iter().enumerate() {
        z.push(u8::from(n + 1 == blocks.len()));
        z.extend((block.len() as u16).to_le_bytes());
        z.extend((!(block.len() as u16)).to_le_bytes());
        z.extend(*block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for byte in &raw {
        a = (a + u32::from(*byte)) % 65521;
        b = (b + a) % 65521;
    }
    z.extend(((b << 16) | a).to_be_bytes());
    let mut header = Vec::new();
    header.extend((W as u32).to_be_bytes());
    header.extend((H as u32).to_be_bytes());
    header.extend([8, 2, 0, 0, 0]); // 8 bits, RGB
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    chunk(&mut png, b"IHDR", &header);
    chunk(&mut png, b"IDAT", &z);
    chunk(&mut png, b"IEND", &[]);
    png
}

fn sample_agent_chats() -> Vec<(String, Vec<TranscriptEntry>)> {
    let mut dev = Vec::new();
    tool(
        &mut dev,
        "Read",
        serde_json::json!({ "file_path": "src/theme/tokens.ts" }),
    );
    say(
        &mut dev,
        TranscriptItem::AgentMessage {
            text: "Je remplace les couleurs codées en dur par les jetons du thème.".into(),
        },
    );
    tool(
        &mut dev,
        "Edit",
        serde_json::json!({ "file_path": "src/pages/Attendees.tsx" }),
    );
    vec![
        ("superviseur".into(), Vec::new()),
        ("dev-1".into(), dev),
        ("dev-2".into(), Vec::new()),
    ]
}

fn sample_chats() -> Vec<ChatDetail> {
    let summary = |id: &str, title: &str, agent: &str, minutes_ago| ChatSummary {
        id: ChatId::from(id),
        title: title.into(),
        agent: agent.into(),
        agent_def: "chat".into(),
        minutes_ago,
    };
    let empty = |s: ChatSummary| ChatDetail {
        summary: s,
        entries: Vec::new(),
        live: None,
        writing: None,
        home: "~/HoneyPot/projects/honeypot".into(),
        changed: Vec::new(),
    };
    vec![
        ChatDetail {
            summary: summary(
                "chat-quotas",
                "Comment marchent les quotas Codex ?",
                "claude · sonnet",
                0,
            ),
            entries: {
                let mut e = Vec::new();
                human_with_images(
                    &mut e,
                    "Regarde comment Codex compte ses limites d'usage. On peut les lire avant de lancer un agent ?",
                    &["capture-quotas.png"],
                );
                tool(
                    &mut e,
                    "Read",
                    serde_json::json!({ "file_path": "notes/codex-acp.md" }),
                );
                say(
                    &mut e,
                    TranscriptItem::Permission {
                        request: RequestId::from("chat-perm-0"),
                        tool: "Bash".into(),
                        input: serde_json::json!({ "command": "codex --help" }),
                        decision: Some(honeypot_core::PermissionDecision::AllowOnce),
                        answered_at: Some(mock_ago(4 * 60)),
                    },
                );
                tool(
                    &mut e,
                    "Bash",
                    serde_json::json!({ "command": "codex --help" }),
                );
                tool(
                    &mut e,
                    "WebSearch",
                    serde_json::json!({ "query": "docs Codex" }),
                );
                say(&mut e, TranscriptItem::AgentMessage { text: "Oui, en partie. Codex renvoie ses limites dans chaque réponse du protocole ACP (le protocole standard qui relie un éditeur à un agent).".into() });
                say(&mut e, TranscriptItem::AgentMessage { text: "HoneyPot peut donc lire le quota restant après le premier appel. Il ne peut pas le lire avant. J'ai noté les détails dans notes/quotas.md, dans le dossier maison.".into() });
                say(&mut e, TranscriptItem::TurnCompleted);
                human(&mut e, "Parfait. Ajoute un point au plan de l'étape 5.");
                say(
                    &mut e,
                    TranscriptItem::Permission {
                        request: RequestId::from("chat-perm-1"),
                        tool: "Edit".into(),
                        input: serde_json::json!({ "file_path": "plan-v1.md" }),
                        decision: None,
                        answered_at: None,
                    },
                );
                e
            },
            live: Some(LiveSession {
                busy: true,
                accepts_images: true,
                queues_mid_turn: false,
            }),
            writing: Some("plan-v1.md".into()),
            home: "~/HoneyPot/projects/honeypot".into(),
            changed: vec![
                ("notes/quotas.md".into(), FileChange::Created),
                ("plan-v1.md".into(), FileChange::Modified),
            ],
        },
        empty(summary(
            "chat-mobile",
            "Idées pour le mode mobile",
            "claude · sonnet",
            24 * 60,
        )),
        empty(summary(
            "chat-gpui",
            "Comparer GPUI et Tauri",
            "codex · gpt-5",
            3 * 24 * 60,
        )),
        empty(summary(
            "chat-spec",
            "Relire la spec v0.4",
            "claude · opus",
            4 * 24 * 60,
        )),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_core::KanbanColumn;

    #[test]
    fn the_demo_image_is_a_png_of_the_expected_size() {
        let png = sample_png();
        assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        assert_eq!(&png[16..24], &[0, 0, 0, 96, 0, 0, 0, 64]);
        assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");
    }

    #[test]
    fn editing_a_task_changes_its_fields_and_its_dependency() {
        let client = MockClient::new();
        let task = TaskId::from("t-codex");
        let before = client.task_fields(&task).unwrap();
        assert_eq!(before.depends_on, Some(TaskId::from("t-quota")));
        client
            .update_task(
                &task,
                TaskEdit {
                    title: "Nouveau titre".into(),
                    description: "Détails".into(),
                    criteria: vec!["a".into(), "b".into()],
                    depends_on: None,
                },
            )
            .unwrap();
        let after = client.task_fields(&task).unwrap();
        assert_eq!(after.title, "Nouveau titre");
        assert_eq!(after.description, "Détails");
        assert_eq!(after.criteria, ["a", "b"]);
        assert_eq!(after.depends_on, None);
        let card = client
            .kanban()
            .unwrap()
            .into_iter()
            .find(|c| c.id == task)
            .unwrap();
        assert_eq!(card.title, "Nouveau titre");
        assert!(matches!(
            client.update_task(
                &TaskId::from("nope"),
                TaskEdit {
                    title: "x".into(),
                    description: String::new(),
                    criteria: vec![],
                    depends_on: None,
                }
            ),
            Err(ClientError::NotFound(_))
        ));
    }

    #[test]
    fn removing_a_project_hides_it_and_makes_it_addable_again() {
        let client = MockClient::new();
        // A project with a live execution refuses the removal, like the service.
        let tasks = client.kanban().unwrap();
        let busy = client
            .projects()
            .unwrap()
            .into_iter()
            .map(|p| p.id)
            .find(|id| crate::viewmodel::running_executions(&tasks, id) > 0);
        if let Some(busy) = busy {
            assert!(matches!(
                client.remove_project(&busy),
                Err(ClientError::Api { ref code, .. }) if code == "project_busy"
            ));
        }

        // A project without live executions goes away and can be added again.
        let free = ProjectId::from("docs-site");
        client.add_project(&free).unwrap();
        client.remove_project(&free).unwrap();
        assert!(client.projects().unwrap().iter().all(|p| p.id != free));
        assert!(client.addable_projects().unwrap().contains(&free));
        assert!(matches!(
            client.remove_project(&free),
            Err(ClientError::Api { ref code, .. }) if code == "unknown_project"
        ));
        client.add_project(&free).unwrap();
        assert!(client.projects().unwrap().iter().any(|p| p.id == free));
    }

    #[test]
    fn closing_a_finished_task_moves_it_out_of_the_kanban_until_reopened() {
        let client = MockClient::new();
        let tasks = client.kanban().unwrap();
        // A live task refuses the close, like the service.
        if let Some(live) = tasks
            .iter()
            .find(|t| t.status.is_some_and(|s| !api::is_final(s)))
        {
            assert!(matches!(
                client.close_task(&live.project, &live.id),
                Err(ClientError::Api { ref code, .. }) if code == "execution_active"
            ));
        }
        let done = tasks
            .iter()
            .find(|t| t.status.is_some_and(api::is_final))
            .expect("a finished demo task")
            .clone();
        let report = client.close_task(&done.project, &done.id).unwrap();
        assert!(!report.is_empty());
        assert!(client.kanban().unwrap().iter().all(|t| t.id != done.id));
        assert_eq!(client.closed_tasks().unwrap()[0].id, done.id);

        client.reopen_task(&done.project, &done.id).unwrap();
        assert!(client.kanban().unwrap().iter().any(|t| t.id == done.id));
        assert!(client.closed_tasks().unwrap().is_empty());
    }

    #[test]
    fn the_demo_inbox_has_one_alert_per_rule_and_dismissing_one_removes_it() {
        let client = MockClient::new();
        let alerts = |c: &MockClient| -> Vec<StallRule> {
            c.inbox()
                .unwrap()
                .iter()
                .filter_map(|d| match d.body {
                    DecisionBody::StuckAlert { rule, .. } => Some(rule),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(
            alerts(&client),
            vec![
                StallRule::NoProgress,
                StallRule::RepeatedError,
                StallRule::LoopNearMax
            ]
        );
        assert!(client.inbox().unwrap().iter().any(|d| d.overdue));
        client
            .dismiss_alert(&RequestId::from("alert-quota"))
            .unwrap();
        assert_eq!(alerts(&client).len(), 2);
        // Already gone: not an error.
        client
            .dismiss_alert(&RequestId::from("alert-quota"))
            .unwrap();
    }

    #[test]
    fn answering_removes_the_decision_and_resumes_the_task() {
        let client = MockClient::new();
        let before = client.inbox().unwrap().len();
        client
            .answer(
                &RequestId::from("req-perm"),
                AnswerRequest {
                    answer: Answer::Allow(PermissionScope::Once),
                    comment: None,
                },
            )
            .unwrap();
        assert_eq!(client.inbox().unwrap().len(), before - 1);
        let card = client
            .kanban()
            .unwrap()
            .into_iter()
            .find(|t| t.id.as_str() == "t-dates")
            .unwrap();
        assert_eq!(card.status, Some(ExecutionStatus::Running));
    }

    #[test]
    fn messages_and_chats_grow_their_transcripts() {
        let client = MockClient::new();
        let exec = exec_id(LIVE_TASK);
        let sessions = client.sessions(&exec).unwrap();
        assert!(sessions.iter().any(|s| s.agent == "dev-1"), "{sessions:?}");
        let before = client.transcript(&exec, "dev-1").unwrap().entries.len();
        let message = OutgoingMessage {
            text: "Use the tokens".into(),
            images: Vec::new(),
        };
        client
            .send_message(&exec, "dev-1", message.clone())
            .unwrap();
        assert_eq!(
            client.transcript(&exec, "dev-1").unwrap().entries.len(),
            before + 3
        );
        assert!(
            client
                .send_message(&exec, "nobody", message.clone())
                .is_err()
        );

        let chat = client
            .create_chat(&ProjectId::from("honeypot"), NewChat::default())
            .unwrap();
        client.send_chat(&chat, message).unwrap();
        let detail = client.chat(&chat).unwrap();
        assert_eq!(detail.summary.title, "Use the tokens");
        assert_eq!(detail.entries.len(), 3);
    }

    #[test]
    fn reorder_only_touches_the_project_todo_slots() {
        let client = MockClient::new();
        let project = ProjectId::from("honeypot");
        client
            .reorder_todo(
                &project,
                vec![TaskId::from("t-trans"), TaskId::from("t-codex")],
            )
            .unwrap();
        let order: Vec<String> = client
            .kanban()
            .unwrap()
            .into_iter()
            .filter(|t| t.status.is_none() && t.project == project)
            .map(|t| t.id.to_string())
            .collect();
        assert_eq!(order, ["t-trans", "t-codex"]);
    }

    #[test]
    fn every_task_in_a_waiting_column_has_a_pending_decision() {
        let client = MockClient::new();
        let inbox = client.inbox().unwrap();
        for card in client.kanban().unwrap() {
            if matches!(
                KanbanColumn::from_execution(card.status),
                KanbanColumn::WaitingAnswer | KanbanColumn::ToReview
            ) {
                assert!(
                    inbox.iter().any(|d| d.task == card.id),
                    "{} has no decision",
                    card.title
                );
            }
        }
    }
}
