//! Configuration of the service process.

pub use honeypot_api::settings::RootSource;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use honeypot_core::HarnessKind;
use honeypot_engine::{GitHost, HarnessRegistry};
use honeypot_harness::acp_agent::AcpAgentHarness;
use honeypot_harness::antigravity::AntigravityHarness;
use honeypot_harness::claude::{ClaudeConfig, ClaudeHarness};
use honeypot_harness::codex::CodexHarness;
use honeypot_harness::fake::{FakeHarness, FakeScript};
use honeypot_harness::opencode::OpencodeHarness;
use honeypot_harness::pi::PiHarness;
use honeypot_store::{DataLayout, MachineSettings};
use honeypot_workspace::git_host::CliGitHost;
use honeypot_workspace::tickets::TicketReader;

use crate::mobile::MobileSetup;
use crate::sign_in::SignInSetup;
use crate::task_concierge::Timings;

/// Default port of the local API.
pub const DEFAULT_PORT: u16 = 7420;

/// When to write snapshots of the projected states (journals stay the source of truth).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnapshotPolicy {
    /// A snapshot after this many events appended to a journal.
    pub every: u64,
    /// Number of snapshots kept per journal.
    pub keep: usize,
}

impl Default for SnapshotPolicy {
    fn default() -> Self {
        Self {
            every: 200,
            keep: 3,
        }
    }
}

/// Dev option: the fake harness (spec §6), never a real LLM.
#[derive(Debug, Clone, Default)]
pub struct FakeSetup {
    /// YAML scenario (see `honeypot_harness::fake`). `None` = a single message turn.
    pub script: Option<PathBuf>,
}

/// Where the harnesses come from.
#[derive(Clone)]
pub enum HarnessSetup {
    /// The connectors of the real harnesses, plus the fake one when asked.
    Real { fake: Option<FakeSetup> },
    /// A registry built by the caller (tests).
    Custom(HarnessRegistry),
}

impl HarnessSetup {
    pub fn build(&self) -> anyhow::Result<HarnessRegistry> {
        match self {
            Self::Custom(registry) => Ok(registry.clone()),
            Self::Real { fake } => {
                let mut registry = HarnessRegistry::new();
                // The human reads each paragraph as soon as it is written.
                let claude = ClaudeHarness::new(ClaudeConfig {
                    include_partial_messages: true,
                    ..ClaudeConfig::default()
                });
                registry.register(HarnessKind::Claude, Arc::new(claude));
                registry.register(HarnessKind::Codex, Arc::new(CodexHarness::new()));
                registry.register(
                    HarnessKind::Antigravity,
                    Arc::new(AntigravityHarness::new()),
                );
                registry.register(HarnessKind::Opencode, Arc::new(OpencodeHarness::new()));
                registry.register(HarnessKind::Pi, Arc::new(PiHarness::new()));
                registry.register(HarnessKind::Acp, Arc::new(AcpAgentHarness::new()));
                if let Some(fake) = fake {
                    let script = match &fake.script {
                        Some(path) => FakeScript::from_file(path)
                            .with_context(|| format!("reading {}", path.display()))?,
                        None => FakeScript::from_yaml(
                            "turns:\n  - events:\n      - { type: message, text: \"fake agent: done\" }\n",
                        )?,
                    };
                    registry
                        .register_bridged(HarnessKind::Fake, Arc::new(FakeHarness::new(script)));
                }
                Ok(registry)
            }
        }
    }
}

/// Everything `Service::start` needs.
#[derive(Clone)]
pub struct ServiceConfig {
    pub layout: DataLayout,
    /// HoneyPot root folder (configuration, spec §4).
    pub root: PathBuf,
    pub addr: SocketAddr,
    pub harnesses: HarnessSetup,
    /// What pushes the branches and opens the pull requests.
    pub git_host: Arc<dyn GitHost>,
    /// What reads the tickets of GitHub and Azure DevOps.
    pub tickets: Arc<dyn TicketReader>,
    pub snapshots: SnapshotPolicy,
    /// Watch the root folder and reload the catalog on change.
    pub watch_root: bool,
    /// Where [`ServiceConfig::root`] comes from.
    pub root_source: RootSource,
    /// The time the time-based rules (stall alerts, overdue decisions) read.
    pub clock: Clock,
    /// The local time zone of the concierge's digest time (spec §17): the system's.
    pub time_zone: jiff::tz::TimeZone,
    /// How long the concierge of a task holds a question.
    pub concierge_timings: Timings,
    /// The Claude account the human signs in to.
    pub sign_in: SignInSetup,
    /// Where the phones come in, once the human lets them.
    pub mobile: MobileSetup,
    /// How often the harnesses are asked what is left of their accounts.
    pub limits_every: Duration,
    /// How often the sites are asked about the open pull requests.
    pub pulls_every: Duration,
    /// Writes the performance traces (`honeypot-trace`): the debug mode.
    pub traces: bool,
}

/// A source of the current time. The system clock, except in tests that need time to
/// pass faster (the journals keep their own timestamps).
#[derive(Clone)]
pub struct Clock(Arc<dyn Fn() -> jiff::Timestamp + Send + Sync>);

impl Clock {
    pub fn system() -> Self {
        Self(Arc::new(jiff::Timestamp::now))
    }

    pub fn new(now: impl Fn() -> jiff::Timestamp + Send + Sync + 'static) -> Self {
        Self(Arc::new(now))
    }

    pub fn now(&self) -> jiff::Timestamp {
        (self.0)()
    }
}

impl Default for Clock {
    fn default() -> Self {
        Self::system()
    }
}

/// The root folder to load: `--root` / `HONEYPOT_ROOT` (`explicit`), else the machine
/// settings. `Ok(None)` when neither gives one (first launch).
pub fn resolve_root(
    layout: &DataLayout,
    explicit: Option<PathBuf>,
) -> anyhow::Result<Option<(PathBuf, RootSource)>> {
    if let Some(root) = explicit {
        return Ok(Some((root, RootSource::Override)));
    }
    let settings = MachineSettings::load(layout)?;
    Ok(settings.root.map(|root| (root, RootSource::Settings)))
}

impl ServiceConfig {
    pub fn new(layout: DataLayout, root: impl Into<PathBuf>) -> Self {
        Self {
            layout,
            root: root.into(),
            addr: SocketAddr::from((Ipv4Addr::LOCALHOST, DEFAULT_PORT)),
            harnesses: HarnessSetup::Real { fake: None },
            git_host: Arc::new(CliGitHost::default()),
            tickets: Arc::new(CliGitHost::default()),
            snapshots: SnapshotPolicy::default(),
            watch_root: true,
            root_source: RootSource::Override,
            clock: Clock::system(),
            time_zone: jiff::tz::TimeZone::try_system().unwrap_or(jiff::tz::TimeZone::UTC),
            concierge_timings: Timings::default(),
            sign_in: SignInSetup::default(),
            mobile: MobileSetup::default(),
            limits_every: Duration::from_secs(10 * 60),
            pulls_every: Duration::from_secs(3 * 60),
            traces: false,
        }
    }
}
