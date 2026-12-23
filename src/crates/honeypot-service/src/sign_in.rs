//! Signing in to Claude again: the sign-in the human asks for, and the watch for the one they
//! do elsewhere. Either way, the agents that wait for it go on.

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use axum::http::StatusCode;
use honeypot_core::HarnessKind;
use honeypot_harness::claude::{ClaudeAccount, SignIn};
use serde::Serialize;
use tokio::sync::{mpsc, watch};

use crate::core::{Core, Frame};
use crate::error::{ApiError, ApiResult};

/// The account agents sign in to, and the delays (shorter in tests).
#[derive(Clone)]
pub struct SignInSetup {
    pub account: Arc<ClaudeAccount>,
    /// What a sign-in gets before it is given up.
    pub limit: Duration,
    /// How often a sign-in done elsewhere is looked for, while agents wait for one.
    pub poll: Duration,
}

impl Default for SignInSetup {
    fn default() -> Self {
        Self {
            account: ClaudeAccount::shared(),
            limit: Duration::from_secs(10 * 60),
            poll: Duration::from_secs(5),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
enum FlowState {
    /// No sign-in was asked since the service started.
    #[default]
    Idle,
    Running,
    Succeeded,
    Failed,
    TimedOut,
    Cancelled,
}

/// The sign-in asked last.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Flow {
    state: FlowState,
    /// The address to open when the browser did not open by itself.
    url: Option<String>,
    /// The site shows a code to paste.
    needs_code: bool,
    #[serde(skip)]
    commands: Option<mpsc::Sender<Command>>,
}

impl Flow {
    fn runs(&self) -> bool {
        self.state == FlowState::Running
    }
}

#[derive(Debug)]
enum Command {
    Code(String),
    Cancel,
}

/// `GET /harnesses/claude/sign-in`.
#[derive(Debug, Serialize)]
pub struct SignInStatus {
    harness: HarnessKind,
    /// `null`: cannot tell.
    signed_in: Option<bool>,
    /// What authenticates Claude instead of the claude.ai sign-in (`api_key`, `gateway`,
    /// `oauth_token`, `bedrock`, `vertex`): signing in changes nothing then.
    external: Option<&'static str>,
    can_sign_in: bool,
    /// Agents and chats that go on after the sign-in.
    waiting_agents: usize,
    flow: Flow,
}

pub struct SignInDesk {
    core: Arc<Core>,
    setup: SignInSetup,
    flow: watch::Sender<Flow>,
}

const CLAUDE: HarnessKind = HarnessKind::Claude;
const MAX_CODE: usize = 4096;

impl SignInDesk {
    pub fn new(core: Arc<Core>, setup: SignInSetup) -> Arc<Self> {
        Arc::new(Self {
            core,
            setup,
            flow: watch::Sender::default(),
        })
    }

    pub async fn status(&self) -> SignInStatus {
        let external = self.setup.account.external();
        let waiting_agents = self.core.engine.signed_out(CLAUDE).map_or(0, |s| s.agents);
        let signed_in = match (waiting_agents, external) {
            (0, None) => self.setup.account.signed_in().await,
            (0, Some(_)) => None,
            _ => Some(false),
        };
        SignInStatus {
            harness: CLAUDE,
            signed_in,
            external,
            can_sign_in: external.is_none(),
            waiting_agents,
            flow: self.flow.borrow().clone(),
        }
    }

    /// Starts `claude auth login`, which opens the browser itself.
    pub fn start(self: &Arc<Self>) -> ApiResult<()> {
        if let Some(external) = self.setup.account.external() {
            return Err(ApiError::conflict(
                "sign_in_external",
                format!("Claude is authenticated by {external}"),
            ));
        }
        let (commands, received) = mpsc::channel(4);
        let started = self.flow.send_if_modified(|flow| {
            if flow.runs() {
                return false;
            }
            *flow = Flow {
                state: FlowState::Running,
                commands: Some(commands),
                ..Flow::default()
            };
            true
        });
        if !started {
            return Err(ApiError::conflict(
                "sign_in_running",
                "a sign-in already runs",
            ));
        }
        match self.setup.account.start_sign_in() {
            Ok(sign_in) => {
                tokio::spawn(Arc::clone(self).follow(sign_in, received));
                self.changed();
                Ok(())
            }
            Err(e) => {
                self.finish(FlowState::Failed);
                Err(ApiError::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "sign_in_failed",
                    e.to_string(),
                ))
            }
        }
    }

    /// Gives the CLI the code the site showed.
    pub async fn submit_code(&self, code: &str) -> ApiResult<()> {
        let code = code.trim();
        if code.is_empty() || code.len() > MAX_CODE || code.chars().any(char::is_control) {
            return Err(ApiError::invalid("invalid_code", "not a sign-in code"));
        }
        let commands = self.flow.borrow().commands.clone();
        let sent = match commands {
            Some(commands) => commands.send(Command::Code(code.to_owned())).await.is_ok(),
            None => false,
        };
        if sent {
            Ok(())
        } else {
            Err(ApiError::conflict("no_sign_in", "no sign-in runs"))
        }
    }

    /// Gives up the running sign-in, if any, and waits for its end.
    pub async fn cancel(&self) {
        let commands = self.flow.borrow().commands.clone();
        if let Some(commands) = commands {
            let _ = commands.send(Command::Cancel).await;
            // The sender lives in `self`.
            let _ = self.flow.subscribe().wait_for(|flow| !flow.runs()).await;
        }
    }

    fn changed(&self) {
        self.core.publish(Frame::SignInChanged);
    }

    fn finish(&self, state: FlowState) {
        self.flow.send_replace(Flow {
            state,
            ..Flow::default()
        });
        self.changed();
    }

    /// The running sign-in, to its end.
    async fn follow(self: Arc<Self>, mut sign_in: SignIn, mut commands: mpsc::Receiver<Command>) {
        let deadline = tokio::time::Instant::now() + self.setup.limit;
        let mut updates = sign_in.updates();
        let mut updating = true;
        let state = loop {
            tokio::select! {
                ok = sign_in.wait() => {
                    break if ok { FlowState::Succeeded } else { FlowState::Failed };
                }
                more = updates.changed(), if updating => {
                    updating = more.is_ok();
                    let progress = updates.borrow_and_update().clone();
                    self.flow.send_modify(|flow| {
                        flow.url = progress.url;
                        flow.needs_code = progress.needs_code;
                    });
                    self.changed();
                }
                command = commands.recv() => match command {
                    Some(Command::Code(code)) => {
                        if let Err(e) = sign_in.submit_code(&code).await {
                            tracing::warn!(error = %e, "the sign-in did not take the code");
                        }
                    }
                    Some(Command::Cancel) | None => {
                        sign_in.cancel().await;
                        break FlowState::Cancelled;
                    }
                },
                () = tokio::time::sleep_until(deadline) => {
                    sign_in.cancel().await;
                    break FlowState::TimedOut;
                }
            }
        };
        // Whatever the end, the sign-in may have been written.
        self.setup.account.forget().await;
        if state == FlowState::Succeeded {
            self.core.engine.signed_in(CLAUDE);
        }
        self.finish(state);
    }

    /// While agents wait, looks for a sign-in done elsewhere (a terminal, another app).
    pub async fn watch(self: Arc<Self>) {
        let mut stop = self.core.subscribe_shutdown();
        let mut seen = Seen::default();
        loop {
            tokio::select! {
                _ = stop.wait_for(|stopped| *stopped) => return,
                () = tokio::time::sleep(self.setup.poll) => {}
            }
            let waiting = self.core.engine.signed_out(CLAUDE);
            let agents = waiting.map_or(0, |w| w.agents);
            if agents != seen.agents {
                seen.agents = agents;
                self.changed();
            }
            match waiting {
                None => seen = Seen::default(),
                Some(_) if self.flow.borrow().runs() => {}
                Some(waiting) => {
                    if self.signed_in_elsewhere(waiting.since, &mut seen).await {
                        self.core.engine.signed_in(CLAUDE);
                        seen = Seen::default();
                        self.changed();
                    }
                }
            }
        }
    }

    async fn signed_in_elsewhere(&self, since: SystemTime, seen: &mut Seen) -> bool {
        let account = &self.setup.account;
        // An API key or a gateway: nobody signs in, and nothing says that it works again.
        if account.external().is_some() {
            return false;
        }
        let renewed = account.renewed_since(since);
        if seen.since != Some(since) {
            seen.since = Some(since);
            seen.signed_out = false;
            account.forget().await;
        } else if renewed && !seen.renewed {
            account.forget().await;
        }
        seen.renewed = renewed;
        let signed_in = account.signed_in().await;
        // The CLI still says yes when only the server knows that the sign-in is over: it
        // counts when it said no before, or when the sign-in was written since.
        let back = signed_in == Some(true) && (renewed || seen.signed_out);
        seen.signed_out |= signed_in == Some(false);
        back
    }
}

/// What the watch saw while agents wait.
#[derive(Default)]
struct Seen {
    agents: usize,
    since: Option<SystemTime>,
    /// The CLI said that nobody is signed in.
    signed_out: bool,
    renewed: bool,
}
