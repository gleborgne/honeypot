//! The concierge's sessions (spec §17).
//!
//! Each wake-up is one short agent session, run by [`Engine::run_concierge`]:
//! - it waits for a slot of its harness in the global scheduler, with the lowest priority
//!   (any coding agent waiting goes first, see `AgentRequest::background`);
//! - it runs in `<data>/concierge/sessions/<wake>/`, removed afterwards;
//! - it gets no built-in tool, no extra MCP server and not the user's personal settings,
//!   whatever its definition says; only HoneyPot's MCP server, with the `concierge` role,
//!   whose tools are served by the [`ConciergeHost`] the service injects;
//! - every permission it asks for is denied, and never reaches the inbox;
//! - past its maximum duration it is stopped.
//!
//! The service owns the concierge journal: it records the wake-up and its outcome.
//!
//! The concierge of a task ([`ConciergeRun::task`]) runs the same way, with the
//! `task_concierge` role and its tools. Somebody waits for it: it takes its turn like any
//! agent, and gives up when no slot is free in time ([`ConciergeRun::max_wait`]).
//!
//! A small job ([`ConciergeWork::Job`]) has no tool at all, not even those of HoneyPot: one
//! message, and its answer is the text of the agent ([`ConciergeEnd::answer`]).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use honeypot_config::resolve::ResolvedAgent;
use honeypot_core::concierge::{CONCIERGE_AGENT, SmallJob};
use honeypot_core::{HarnessKind, LimitReport, TaskId, ToolSelection};
use honeypot_harness::{
    HarnessEvent, HarnessSession, PermissionDecision, SessionSpec, TokenUsage, UserMessage,
};
use honeypot_mcp::{
    CONCIERGE_TOOLS, CallerIdentity, Role as McpRole, TASK_CONCIERGE_TOOLS, TOKEN_ENV_VAR,
    acp_mcp_server, claude_long_wait_env, claude_mcp_config,
};
use honeypot_trace::{Line, What};
use jiff::Timestamp;
use serde_json::Value;

use crate::execution::Engine;
use crate::execution::agent::{TokenGuard, effort_name};
use crate::scheduler::AgentRequest;
use crate::{ENV_AGENT, ENV_AGENT_ID, ENV_EXECUTION, ENV_MCP_URL, ENV_ROLE, ENV_STEP};

/// Pseudo project of the concierge's scheduler requests: not a valid project name, so it
/// never collides with a real project.
pub const CONCIERGE_PROJECT: &str = "@concierge";

/// [`ENV_ROLE`] of a small job.
pub const JOB_ROLE: &str = "concierge_job";

/// Longest answer of a small job, in bytes; the rest is lost.
const MAX_ANSWER_BYTES: usize = 64 * 1024;

/// Why a concierge tool call failed (shown to the concierge as a tool error).
#[derive(Debug, thiserror::Error)]
pub enum ConciergeToolError {
    #[error("invalid request: {0}")]
    Invalid(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("{0}")]
    Failed(String),
}

/// The service side of the concierge tools (`overview`, `post_note`…): the engine only
/// routes the calls of the `concierge` role to it.
#[async_trait]
pub trait ConciergeHost: Send + Sync + 'static {
    /// Runs the tool `name` for the wake-up `wake`, its arguments already checked against
    /// the tool's request type.
    async fn tool(&self, wake: &str, name: &str, args: Value) -> Result<Value, ConciergeToolError>;
}

/// One wake-up to run.
#[derive(Debug, Clone)]
pub struct ConciergeRun {
    /// Id of the wake-up (the session token's `execution`).
    pub wake: String,
    /// The concierge agent (or its fallback); its tools and MCP servers are ignored.
    pub agent: ResolvedAgent,
    /// The wake-up message.
    pub prompt: String,
    /// Past this, the session is stopped.
    pub max_duration: Duration,
    /// Longest wait for a slot of the harness; `None`: as long as it takes.
    pub max_wait: Option<Duration>,
    pub work: ConciergeWork,
}

/// What a wake-up is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConciergeWork {
    /// The daily digest.
    Digest,
    /// The news of this task.
    Task(String),
    /// A text to write from the message alone. `background`: nobody waits for it, any agent
    /// goes first.
    Job {
        background: bool,
        /// Its name and its task, for the performance traces.
        job: SmallJob,
        task: Option<TaskId>,
    },
}

impl ConciergeRun {
    /// Its tools; `None`: it has none.
    fn tools(&self) -> Option<(McpRole, &'static [&'static str])> {
        match self.work {
            ConciergeWork::Digest => Some((McpRole::Concierge, CONCIERGE_TOOLS)),
            ConciergeWork::Task(_) => Some((McpRole::TaskConcierge, TASK_CONCIERGE_TOOLS)),
            ConciergeWork::Job { .. } => None,
        }
    }

    fn task(&self) -> Option<&String> {
        match &self.work {
            ConciergeWork::Task(task) => Some(task),
            ConciergeWork::Digest | ConciergeWork::Job { .. } => None,
        }
    }

    fn in_background(&self) -> bool {
        matches!(
            self.work,
            ConciergeWork::Digest
                | ConciergeWork::Job {
                    background: true,
                    ..
                }
        )
    }

    /// Its line in the traces, to complete with how it ends.
    fn line(&self) -> Line {
        let (work, task) = match &self.work {
            ConciergeWork::Digest => ("digest", None),
            ConciergeWork::Task(task) => ("task", Some(task.clone())),
            ConciergeWork::Job { job, task, .. } => {
                (job.name(), task.as_ref().map(ToString::to_string))
            }
        };
        let rules = self.agent.instructions.as_ref().map_or(0, String::len);
        let mut line = Line::now(What::Concierge {
            wake: self.wake.clone(),
            work: work.to_owned(),
            harness: self.agent.harness,
            model: self.agent.model.clone(),
            queued_ms: 0,
            rules_bytes: rules as u64,
            prompt_bytes: self.prompt.len() as u64,
            tokens: None,
            outcome: String::new(),
        });
        line.task = task;
        line
    }
}

/// How a wake-up session ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConciergeOutcome {
    /// The turn completed (the service checks whether a digest was published).
    Finished,
    /// No slot was free in time: nothing ran.
    Busy,
    /// Stopped after its maximum duration.
    Timeout,
    /// The harness quota is exhausted (it is now paused in the scheduler).
    Quota,
    /// The harness could not start, failed or exited.
    HarnessError(String),
}

impl ConciergeOutcome {
    fn name(&self) -> &'static str {
        match self {
            Self::Finished => "finished",
            Self::Busy => "busy",
            Self::Timeout => "timeout",
            Self::Quota => "quota",
            Self::HarnessError(_) => "harness_error",
        }
    }
}

/// The end of a wake-up session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConciergeEnd {
    pub outcome: ConciergeOutcome,
    /// What it used. `None`: nothing ran.
    pub session: Option<SessionUse>,
    /// The last message it wrote.
    pub answer: String,
}

/// What a session used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionUse {
    /// `None`: its harness did not say, or the session was cut before its end.
    pub tokens: Option<TokenUsage>,
}

impl ConciergeEnd {
    fn not_run(outcome: ConciergeOutcome) -> Self {
        Self {
            outcome,
            session: None,
            answer: String::new(),
        }
    }
}

impl Engine {
    /// Injects the host of the concierge tools. Without one, they are refused.
    pub fn set_concierge_host(&self, host: Arc<dyn ConciergeHost>) {
        *self
            .services
            .concierge
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(host);
    }

    /// Whether nothing is left of the account new work of `harness` would start under.
    pub fn quota_paused(&self, harness: HarnessKind) -> bool {
        let account = self.services.account_now(harness).key;
        self.services.scheduler.inspect(|s| s.is_paused(&account))
    }

    /// Runs one concierge wake-up to its end (see the module documentation).
    pub async fn run_concierge(&self, run: ConciergeRun) -> ConciergeEnd {
        let tracer = &self.services.tracer;
        let line = tracer.is_on().then(|| run.line());
        let asked = Instant::now();
        let mut slot = None;
        let end = self.play_concierge(run, &mut slot).await;
        if let Some(mut line) = line {
            let started = slot.unwrap_or_else(Instant::now);
            if let What::Concierge {
                queued_ms,
                tokens,
                outcome,
                ..
            } = &mut line.what
            {
                let queued = started.duration_since(asked).as_millis();
                *queued_ms = u64::try_from(queued).unwrap_or(u64::MAX);
                *tokens = end
                    .session
                    .and_then(|s| s.tokens)
                    .and_then(TokenUsage::counted);
                end.outcome.name().clone_into(outcome);
            }
            line.at = Timestamp::now();
            tracer.write(|| line.took(started.elapsed()));
        }
        end
    }

    /// `slot_at`: when it got its slot.
    async fn play_concierge(
        &self,
        run: ConciergeRun,
        slot_at: &mut Option<Instant>,
    ) -> ConciergeEnd {
        let services = Arc::clone(&self.services);
        let kind = run.agent.harness;
        // It reads what others wrote: no tool may be left to it, whoever chose the harness.
        if !kind.runs_concierge() {
            return ConciergeEnd::not_run(ConciergeOutcome::HarnessError(format!(
                "{kind} cannot work without built-in tools"
            )));
        }
        let Some(harness) = services.harnesses.get(kind) else {
            return ConciergeEnd::not_run(ConciergeOutcome::HarnessError(format!(
                "no harness registered for {kind}"
            )));
        };
        if services.hold.is_on() {
            // The service is about to restart: nobody would read the end.
            match run.max_wait {
                None => services.hold.released().await,
                Some(limit) => {
                    let released = tokio::time::timeout(limit, services.hold.released());
                    if released.await.is_err() {
                        return ConciergeEnd::not_run(ConciergeOutcome::Busy);
                    }
                }
            }
        }
        let _works = services.hold.concierge_works();
        let account = services.account_now(kind);
        let mut request = AgentRequest::new(CONCIERGE_PROJECT, account.key.clone());
        if run.in_background() {
            request = request.with_background();
        }
        let slot = services.scheduler.acquire(request);
        let permit = match run.max_wait {
            None => slot.await,
            Some(limit) => match tokio::time::timeout(limit, slot).await {
                Ok(permit) => permit,
                Err(_) => return ConciergeEnd::not_run(ConciergeOutcome::Busy),
            },
        };
        *slot_at = Some(Instant::now());
        let dir = services.layout.concierge_sessions().join(&run.wake);
        if let Err(e) = std::fs::create_dir_all(&dir) {
            return ConciergeEnd::not_run(ConciergeOutcome::HarnessError(format!(
                "cannot create {}: {e}",
                dir.display()
            )));
        }

        let tools = run.tools();
        let role = match tools {
            Some(_) => CONCIERGE_AGENT,
            None => JOB_ROLE,
        };
        let mut env = BTreeMap::from([
            (ENV_EXECUTION.to_owned(), run.wake.clone()),
            (ENV_AGENT_ID.to_owned(), CONCIERGE_AGENT.to_owned()),
            (ENV_AGENT.to_owned(), run.agent.name.clone()),
            (ENV_STEP.to_owned(), CONCIERGE_AGENT.to_owned()),
            (ENV_ROLE.to_owned(), role.to_owned()),
        ]);
        env.extend(account.env.clone());
        let mut mcp_config = None;
        let mut _token = None;
        if let Some((role, _)) = tools
            && let Some(link) = services
                .mcp
                .as_ref()
                .filter(|_| !services.harnesses.bridges_tools(kind))
        {
            let t = link.registry.register(CallerIdentity {
                project: CONCIERGE_PROJECT.to_owned(),
                execution: run.wake.clone(),
                task: run.task().cloned(),
                step: None,
                agent: CONCIERGE_AGENT.to_owned(),
                role,
                hidden: services.harnesses.hidden_outside_runs(&run.agent),
            });
            env.insert(TOKEN_ENV_VAR.to_owned(), t.expose().to_owned());
            env.insert(ENV_MCP_URL.to_owned(), link.url.clone());
            mcp_config = Some(match kind {
                HarnessKind::Codex | HarnessKind::Antigravity => {
                    serde_json::json!({ "mcpServers": [acp_mcp_server(&link.url, &t)] })
                }
                _ => claude_mcp_config(&link.url, &t),
            });
            if kind == HarnessKind::Claude {
                for (key, value) in claude_long_wait_env() {
                    env.insert(key.to_owned(), value);
                }
            }
            _token = Some(TokenGuard {
                registry: link.registry.clone(),
                token: t,
            });
        }
        crate::git_env::add_platform_git_config(&mut env);

        let spec = SessionSpec {
            workdir: dir.clone(),
            additional_dirs: Vec::new(),
            command: None,
            model: run.agent.model.clone(),
            effort: effort_name(&run.agent),
            system_prompt: run.agent.instructions.clone(),
            mcp_config,
            resume: None,
            other_account: false,
            env,
            user_settings: false,
            session_dir: Some(dir.join("session")),
            skills: Vec::new(),
            mcp_servers: Vec::new(),
            tools: ToolSelection {
                allow: Some(Vec::new()),
                deny: None,
            },
            read_only: false,
            codex_full_access: None,
            suggests: false,
        };

        // A bridged harness (the fake one) asks for its tools in its event stream.
        let host = services
            .harnesses
            .bridges_tools(kind)
            .then(|| services.concierge_host())
            .flatten();
        let deadline = tokio::time::Instant::now() + run.max_duration;
        let end = match tokio::time::timeout_at(deadline, harness.start(spec)).await {
            Err(_) => ConciergeEnd::not_run(ConciergeOutcome::Timeout),
            Ok(Err(e)) => ConciergeEnd::not_run(ConciergeOutcome::HarnessError(format!(
                "cannot start the session: {e}"
            ))),
            Ok(Ok(mut session)) => {
                let mut tokens = None;
                let mut answer = String::new();
                let outcome = match tokio::time::timeout_at(
                    deadline,
                    drive(
                        session.as_mut(),
                        &run,
                        host.as_deref(),
                        &mut tokens,
                        &mut answer,
                        &|report| {
                            services.limits_read(&account.key, report);
                        },
                    ),
                )
                .await
                {
                    Ok(outcome) => outcome,
                    Err(_) => ConciergeOutcome::Timeout,
                };
                if let Err(e) = session.stop().await {
                    tracing::debug!(wake = %run.wake, error = %e, "stopping the concierge session");
                }
                ConciergeEnd {
                    outcome,
                    session: Some(SessionUse { tokens }),
                    answer,
                }
            }
        };
        drop(permit);
        if end.outcome == ConciergeOutcome::Quota {
            services.quota.pause(account.key.clone());
            services.scheduler.pause_quota(account.key);
        }
        if let Err(e) = std::fs::remove_dir_all(&dir) {
            tracing::debug!(path = %dir.display(), error = %e, "removing the concierge session folder");
        }
        end
    }
}

/// Sends the wake-up message and follows the turn to its end. `tokens`: what it used, once
/// known. `answer`: its last message.
async fn drive(
    session: &mut dyn HarnessSession,
    run: &ConciergeRun,
    host: Option<&dyn ConciergeHost>,
    tokens: &mut Option<TokenUsage>,
    answer: &mut String,
    limits: &(dyn Fn(LimitReport) + Sync),
) -> ConciergeOutcome {
    if let Err(e) = session.send(UserMessage::text(&run.prompt)).await {
        return ConciergeOutcome::HarnessError(format!("cannot send the wake-up message: {e}"));
    }
    loop {
        let Some(event) = session.next_event().await else {
            return ConciergeOutcome::HarnessError("the session ended during the turn".to_owned());
        };
        match event {
            HarnessEvent::PermissionRequested { request_id, .. } => {
                // The concierge needs no permission: denied, never shown to the human.
                if let Err(e) = session
                    .answer_permission(&request_id, PermissionDecision::Deny)
                    .await
                {
                    return ConciergeOutcome::HarnessError(format!(
                        "cannot answer a permission: {e}"
                    ));
                }
            }
            HarnessEvent::ToolCall { name, input, .. } => {
                let bare = name
                    .strip_prefix("mcp__honeypot__")
                    .or_else(|| name.strip_prefix("honeypot__"))
                    .unwrap_or(&name);
                if let Some(host) =
                    host.filter(|_| run.tools().is_some_and(|(_, tools)| tools.contains(&bare)))
                    && let Err(e) = host.tool(&run.wake, bare, input).await
                {
                    tracing::debug!(wake = %run.wake, tool = bare, error = %e, "concierge tool failed");
                }
            }
            HarnessEvent::TurnCompleted { usage } => {
                *tokens = usage;
                return ConciergeOutcome::Finished;
            }
            HarnessEvent::Message { mut text } => {
                if text.len() > MAX_ANSWER_BYTES {
                    let mut ends = (0..=MAX_ANSWER_BYTES).rev();
                    let end = ends.find(|at| text.is_char_boundary(*at));
                    text.truncate(end.unwrap_or(0));
                }
                *answer = text;
            }
            HarnessEvent::Limits { report } => limits(report),
            HarnessEvent::QuotaExhausted { .. } => return ConciergeOutcome::Quota,
            HarnessEvent::Error { message } | HarnessEvent::SignedOut { message } => {
                return ConciergeOutcome::HarnessError(message);
            }
            HarnessEvent::Exited { code } => {
                return ConciergeOutcome::HarnessError(format!(
                    "the harness exited during the turn (code {code:?})"
                ));
            }
            HarnessEvent::SessionStarted { .. }
            | HarnessEvent::MessageDelta { .. }
            | HarnessEvent::Image { .. }
            | HarnessEvent::ToolResult { .. }
            | HarnessEvent::ContextUse { .. }
            | HarnessEvent::Compacted { .. }
            | HarnessEvent::BackgroundCommand(_)
            | HarnessEvent::OnlyForGood { .. }
            | HarnessEvent::SettingsRefused { .. }
            | HarnessEvent::TurnStopped { .. }
            | HarnessEvent::Plan { .. } => {}
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::sync::Mutex;

    use honeypot_harness::HarnessError;
    use honeypot_harness::fake::{FakeHarness, FakeScript};
    use honeypot_store::DataLayout;

    use super::*;
    use crate::{EngineConfig, HarnessRegistry};

    fn agent() -> ResolvedAgent {
        ResolvedAgent {
            name: CONCIERGE_AGENT.to_owned(),
            harness: HarnessKind::Fake,
            command: None,
            model: None,
            effort: None,
            instructions: Some("digest".to_owned()),
            skills: Vec::new(),
            skill_dirs: BTreeMap::new(),
            tools: ToolSelection::default(),
            permissions: Default::default(),
            mcp_servers: Vec::new(),
            user_settings: true,
            fallback: None,
        }
    }

    fn run(max_duration: Duration) -> ConciergeRun {
        ConciergeRun {
            wake: "w1".to_owned(),
            agent: agent(),
            prompt: "Wake-up".to_owned(),
            max_duration,
            max_wait: None,
            work: ConciergeWork::Digest,
        }
    }

    #[derive(Default)]
    struct Recorder(Mutex<Vec<(String, String, Value)>>);

    #[async_trait]
    impl ConciergeHost for Recorder {
        async fn tool(
            &self,
            wake: &str,
            name: &str,
            args: Value,
        ) -> Result<Value, ConciergeToolError> {
            self.0
                .lock()
                .unwrap()
                .push((wake.to_owned(), name.to_owned(), args));
            Ok(Value::Null)
        }
    }

    /// A session that never answers.
    struct Hang;

    struct HangSession;

    #[async_trait]
    impl honeypot_harness::Harness for Hang {
        fn kind(&self) -> HarnessKind {
            HarnessKind::Fake
        }

        async fn start(&self, _spec: SessionSpec) -> Result<Box<dyn HarnessSession>, HarnessError> {
            Ok(Box::new(HangSession))
        }
    }

    #[async_trait]
    impl HarnessSession for HangSession {
        fn session_id(&self) -> Option<&str> {
            None
        }

        async fn send(&mut self, _message: UserMessage) -> Result<(), HarnessError> {
            Ok(())
        }

        async fn next_event(&mut self) -> Option<HarnessEvent> {
            std::future::pending().await
        }

        async fn answer_permission(
            &mut self,
            _request_id: &str,
            _decision: PermissionDecision,
        ) -> Result<(), HarnessError> {
            Ok(())
        }

        async fn stop(&mut self) -> Result<(), HarnessError> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn a_session_past_its_duration_times_out() {
        let tmp = tempfile::tempdir().unwrap();
        let layout = DataLayout::new(tmp.path());
        let mut harnesses = HarnessRegistry::new();
        harnesses.register(HarnessKind::Fake, Arc::new(Hang));
        let engine = Engine::try_new(EngineConfig::new(layout.clone(), harnesses)).unwrap();
        let end = engine.run_concierge(run(Duration::from_millis(200))).await;
        assert_eq!(end.outcome, ConciergeOutcome::Timeout);
        // It ran: what it used is unknown, not zero.
        assert_eq!(end.session, Some(SessionUse { tokens: None }));
        assert!(!layout.concierge_sessions().join("w1").exists());
    }

    #[tokio::test]
    async fn a_harness_that_keeps_its_tools_never_starts() {
        let tmp = tempfile::tempdir().unwrap();
        let mut harnesses = HarnessRegistry::new();
        harnesses.register(HarnessKind::Antigravity, Arc::new(Hang));
        let layout = DataLayout::new(tmp.path());
        let engine = Engine::try_new(EngineConfig::new(layout, harnesses)).unwrap();
        for work in [
            ConciergeWork::Digest,
            ConciergeWork::Job {
                background: true,
                job: SmallJob::Note,
                task: None,
            },
        ] {
            let mut run = run(Duration::from_millis(200));
            run.agent.harness = HarnessKind::Antigravity;
            run.work = work;
            let end = engine.run_concierge(run).await;
            assert!(matches!(end.outcome, ConciergeOutcome::HarnessError(_)));
            assert_eq!(end.session, None);
        }
    }

    #[tokio::test]
    async fn bridged_tools_reach_the_host_and_permissions_are_denied() {
        let tmp = tempfile::tempdir().unwrap();
        let script = FakeScript::from_yaml(
            r#"
turns:
  - events:
      - { type: permission_requested, request_id: p1, tool: Bash, input: { command: "ls" } }
      - { type: tool_call, id: t1, name: overview, input: {} }
      - { type: tool_call, id: t2, name: mcp__honeypot__post_note, input: { kind: digest, text: "All good." } }
      - { type: tool_call, id: t3, name: write_artifact, input: { name: x.md, content: "x" } }
      - { type: turn_completed, usage: { input_tokens: 900, output_tokens: 40, cached_input_tokens: 600 } }
"#,
        )
        .unwrap();
        let fake = FakeHarness::new(script);
        let mut harnesses = HarnessRegistry::new();
        harnesses.register_bridged(HarnessKind::Fake, Arc::new(fake.clone()));
        let engine =
            Engine::try_new(EngineConfig::new(DataLayout::new(tmp.path()), harnesses)).unwrap();
        let host = Arc::new(Recorder::default());
        engine.set_concierge_host(host.clone());
        let end = engine.run_concierge(run(Duration::from_secs(10))).await;
        assert_eq!(end.outcome, ConciergeOutcome::Finished);
        let tokens = end.session.unwrap().tokens.unwrap();
        assert_eq!((tokens.input_tokens, tokens.output_tokens), (900, 40));
        assert_eq!(tokens.cached_input_tokens, Some(600));
        let calls = host.0.lock().unwrap().clone();
        let names: Vec<&str> = calls.iter().map(|c| c.1.as_str()).collect();
        // Only the concierge tools, never the tools of the execution agents.
        assert_eq!(names, ["overview", "post_note"]);
        assert!(calls.iter().all(|c| c.0 == "w1"));
        assert_eq!(calls[1].2["text"], "All good.");
        assert_eq!(fake.sent()[0].text, "Wake-up");
    }

    #[tokio::test]
    async fn a_job_has_no_tool_and_gives_its_last_message() {
        let tmp = tempfile::tempdir().unwrap();
        let script = FakeScript::from_yaml(
            r#"
turns:
  - events:
      - { type: message, text: "Let me see." }
      - { type: tool_call, id: t1, name: overview, input: {} }
      - { type: message, text: "The answer." }
"#,
        )
        .unwrap();
        let mut harnesses = HarnessRegistry::new();
        harnesses.register_bridged(HarnessKind::Fake, Arc::new(FakeHarness::new(script)));
        let engine =
            Engine::try_new(EngineConfig::new(DataLayout::new(tmp.path()), harnesses)).unwrap();
        let host = Arc::new(Recorder::default());
        engine.set_concierge_host(host.clone());
        let mut job = run(Duration::from_secs(10));
        job.work = ConciergeWork::Job {
            background: false,
            job: SmallJob::Note,
            task: None,
        };
        let end = engine.run_concierge(job).await;
        assert_eq!(end.outcome, ConciergeOutcome::Finished);
        assert_eq!(end.answer, "The answer.");
        assert!(host.0.lock().unwrap().is_empty());
    }
}
