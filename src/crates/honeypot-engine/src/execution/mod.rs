//! The execution runner: starts an execution from a frozen
//! [`ResolvedOrchestration`], drives its steps, journals every durable event and
//! answers the API calls of the UI (human answers, permissions, cancellation).

pub(crate) mod agent;
mod at_rest;
mod control;
pub(crate) mod ctx;
mod flow;
pub(crate) mod hand_back;
pub(crate) mod hold;
mod inbox;
mod launch;
mod live;
pub(crate) mod mail;
pub(crate) mod naming;
pub(crate) mod planned;
mod restart;
mod review;
mod saved;
mod task;
pub(crate) mod team;
pub(crate) mod worktrees;

use std::net::SocketAddr;
use std::sync::Arc;

use honeypot_mcp::{McpServer, SessionRegistry};
use honeypot_store::DataLayout;
use honeypot_trace::Tracer;
use tokio::sync::broadcast;

use crate::actions::{GitHost, UnconfiguredGitHost};
use crate::error::EngineError;
use crate::events::{EVENT_CHANNEL_CAPACITY, EngineEvent};
use crate::mcp::McpLink;
use crate::registry::HarnessRegistry;
use crate::runs::RunHost;
use crate::scheduler::{CheckLocks, SchedulerHandle, SchedulerLimits};
use crate::sync::lock;
use crate::tools::EngineTools;

use crate::quota::QuotaBoard;
use ctx::Services;

pub use agent::Left;
pub use at_rest::{AtRest, at_rest};
pub use ctx::{GateEdits, ReviewWords};
pub use hold::{HeldAgent, HeldAgentState, HeldRun};
pub use launch::{ExecutionHandle, ExecutionOutcome, StartRequest};
pub use review::{INVALID_ANSWER, NO_VERDICT, ReviewRequest};
pub use task::{StartedRun, TaskSpec};

/// Environment variables given to every agent session.
pub const ENV_EXECUTION: &str = "HONEYPOT_EXECUTION";
/// Id of the agent run (`dev-3`): with the execution, what a tool [`crate::tools::Caller`] is.
pub const ENV_AGENT_ID: &str = "HONEYPOT_AGENT_ID";
/// Name of the agent definition (`dev`).
pub const ENV_AGENT: &str = "HONEYPOT_AGENT";
/// Journal id of the step.
pub const ENV_STEP: &str = "HONEYPOT_STEP";
/// `step_agent`, `supervisor` or `sub_agent`.
pub const ENV_ROLE: &str = "HONEYPOT_ROLE";
/// URL of the internal MCP server (when the engine runs one). The session token
/// is in `HONEYPOT_MCP_TOKEN` ([`honeypot_mcp::TOKEN_ENV_VAR`]).
pub const ENV_MCP_URL: &str = "HONEYPOT_MCP_URL";

/// Everything the engine needs.
#[derive(Clone)]
pub struct EngineConfig {
    pub layout: DataLayout,
    pub harnesses: HarnessRegistry,
    pub scheduler: SchedulerHandle,
    pub git_host: Arc<dyn GitHost>,
    /// Address the internal MCP server binds (`127.0.0.1:0` for any free port).
    /// `None`: no server; harnesses then only reach the tools when bridged.
    pub mcp: Option<SocketAddr>,
    /// Performance traces, off by default.
    pub tracer: Tracer,
}

/// Agents of one task working at once; the others wait their turn.
const AGENTS_PER_TASK: usize = 8;

impl std::fmt::Debug for EngineConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EngineConfig")
            .field("layout", &self.layout)
            .field("harnesses", &self.harnesses)
            .field("mcp", &self.mcp)
            .finish_non_exhaustive()
    }
}

impl EngineConfig {
    /// Default scheduler (only the limit per task) and no git host.
    pub fn new(layout: DataLayout, harnesses: HarnessRegistry) -> Self {
        Self {
            layout,
            harnesses,
            scheduler: SchedulerHandle::new(
                SchedulerLimits::default().with_per_task(AGENTS_PER_TASK),
            ),
            git_host: Arc::new(UnconfiguredGitHost),
            mcp: None,
            tracer: Tracer::off(),
        }
    }

    /// Runs the internal MCP server on `addr` (loopback only, e.g.
    /// `127.0.0.1:0`): every agent session then gets a token, the server URL and
    /// the harness-specific MCP configuration.
    pub fn with_mcp(mut self, addr: SocketAddr) -> Self {
        self.mcp = Some(addr);
        self
    }

    pub fn with_scheduler(mut self, scheduler: SchedulerHandle) -> Self {
        self.scheduler = scheduler;
        self
    }

    pub fn with_tracer(mut self, tracer: Tracer) -> Self {
        self.tracer = tracer;
        self
    }

    pub fn with_git_host(mut self, git_host: Arc<dyn GitHost>) -> Self {
        self.git_host = git_host;
        self
    }
}

/// The orchestration engine. Cheap to clone.
#[derive(Clone)]
pub struct Engine {
    pub(crate) services: Arc<Services>,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine").finish_non_exhaustive()
    }
}

impl Engine {
    /// Builds the engine.
    ///
    /// # Panics
    ///
    /// Only with [`EngineConfig::with_mcp`], when the MCP server cannot start
    /// (address in use, no tokio runtime): use [`Engine::try_new`] to handle it.
    pub fn new(config: EngineConfig) -> Self {
        match Self::try_new(config) {
            Ok(engine) => engine,
            Err(e) => panic!("cannot build the engine: {e}"),
        }
    }

    /// Builds the engine, starting the MCP server if configured. With a server,
    /// must be called from a tokio runtime.
    pub fn try_new(config: EngineConfig) -> Result<Self, EngineError> {
        let (events, _) = broadcast::channel(EVENT_CHANNEL_CAPACITY);
        let listener = match config.mcp {
            Some(addr) => {
                if tokio::runtime::Handle::try_current().is_err() {
                    return Err(EngineError::Invalid(
                        "the MCP server needs a tokio runtime".to_owned(),
                    ));
                }
                let listener = std::net::TcpListener::bind(addr)
                    .map_err(|e| EngineError::Invalid(format!("cannot bind {addr}: {e}")))?;
                let local = listener
                    .local_addr()
                    .map_err(|e| EngineError::Invalid(format!("MCP server address: {e}")))?;
                Some((listener, local))
            }
            None => None,
        };
        let mcp = listener.as_ref().map(|(_, local)| McpLink {
            registry: SessionRegistry::new(),
            url: format!("http://{local}{}", honeypot_mcp::server::MCP_PATH),
            handle: std::sync::Mutex::new(None),
        });
        let services = Arc::new(Services {
            layout: config.layout,
            harnesses: config.harnesses,
            scheduler: config.scheduler,
            check_locks: CheckLocks::new(),
            git_host: config.git_host,
            tracer: config.tracer,
            events,
            quota: QuotaBoard::default(),
            sign_in: Default::default(),
            executions: std::sync::Mutex::new(Default::default()),
            reopening: std::sync::Mutex::new(()),
            mcp,
            chats: Default::default(),
            typing: Arc::default(),
            runs: std::sync::RwLock::new(None),
            documents: std::sync::RwLock::new(None),
            tasks: std::sync::RwLock::new(None),
            accounts: std::sync::RwLock::new(None),
            concierge: std::sync::RwLock::new(None),
            hold: Default::default(),
        });
        if let (Some((listener, _)), Some(link)) = (listener, services.mcp.as_ref()) {
            let handle = McpServer::start_on(
                link.registry.clone(),
                crate::mcp::engine_backend(&services),
                listener,
            )
            .map_err(|e| EngineError::Invalid(format!("cannot start the MCP server: {e}")))?;
            *lock(&link.handle) = Some(handle);
        }
        Ok(Self { services })
    }

    /// URL of the internal MCP server (`http://127.0.0.1:<port>/mcp`), if running.
    pub fn mcp_url(&self) -> Option<String> {
        self.services.mcp.as_ref().map(|m| m.url.clone())
    }

    /// Session tokens of the internal MCP server, if running: one per live agent
    /// session (registered when the session starts, revoked when it ends).
    pub fn mcp_sessions(&self) -> Option<SessionRegistry> {
        self.services.mcp.as_ref().map(|m| m.registry.clone())
    }

    /// Stops the internal MCP server (in-flight tool calls are cancelled).
    pub fn shutdown_mcp(&self) {
        if let Some(link) = &self.services.mcp
            && let Some(handle) = lock(&link.handle).take()
        {
            handle.shutdown();
        }
    }

    /// Live events of every execution: journaled events, streaming deltas,
    /// notifications, task proposals.
    pub fn subscribe(&self) -> broadcast::Receiver<EngineEvent> {
        self.services.events.subscribe()
    }

    /// Injects what starts the runs agents ask for. Without it, `start_run` is refused.
    pub fn set_run_host(&self, host: Arc<dyn RunHost>) {
        *self
            .services
            .runs
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(host);
    }

    /// Injects what stores the documents of the tasks. Without it, their tools are refused.
    pub fn set_document_host(&self, host: Arc<dyn crate::documents::DocumentHost>) {
        *self
            .services
            .documents
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(host);
    }

    /// Injects what keeps the tasks. Without it, their tools are refused.
    pub fn set_task_host(&self, host: Arc<dyn crate::tasks::TaskHost>) {
        *self
            .services
            .tasks
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(host);
    }

    /// The tools API, for the MCP server.
    pub fn tools(&self) -> EngineTools {
        EngineTools::new(Arc::clone(&self.services))
    }

    pub fn scheduler(&self) -> &SchedulerHandle {
        &self.services.scheduler
    }

    pub fn layout(&self) -> &DataLayout {
        &self.services.layout
    }
}
