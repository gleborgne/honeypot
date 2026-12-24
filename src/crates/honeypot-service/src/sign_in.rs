//! Signing in to an account: the sign-in the human asks for, and the watch for the one they do
//! elsewhere. Either way, the agents that wait for it go on. The harness does it all with its
//! own command: HoneyPot asks for no password and keeps no token.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use axum::http::StatusCode;
use honeypot_core::HarnessKind;
use honeypot_engine::scheduler::QuotaKey;
use honeypot_harness::account::HarnessAccount;
use honeypot_harness::sign_in::SignIn;
use serde::Serialize;
use tokio::sync::{mpsc, watch};

use crate::core::{Core, Frame, lock};
use crate::error::{ApiError, ApiResult};

/// The sign-ins of the machine, and the delays (shorter in tests).
#[derive(Clone)]
pub struct SignInSetup {
    /// One per harness HoneyPot can sign in to. The other accounts of these harnesses are made
    /// from it.
    pub logins: Vec<Arc<HarnessAccount>>,
    /// What a sign-in gets before it is given up.
    pub limit: Duration,
    /// How often a sign-in done elsewhere is looked for, while agents wait for one.
    pub poll: Duration,
}

impl Default for SignInSetup {
    fn default() -> Self {
        Self {
            logins: std::iter::once(HarnessAccount::claude())
                .chain(HarnessAccount::of_machine(HarnessKind::Codex).map(Arc::new))
                .collect(),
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

/// `GET /harnesses/claude/sign-in`, `GET /harnesses/claude%2Fwork/sign-in`.
#[derive(Debug, Serialize)]
pub struct SignInStatus {
    /// `claude`, `claude/work`.
    quota: String,
    harness: HarnessKind,
    /// `null`: cannot tell.
    signed_in: Option<bool>,
    /// What authenticates the harness instead of its sign-in (`api_key`, `gateway`,
    /// `oauth_token`, `bedrock`, `vertex`): signing in changes nothing then.
    external: Option<&'static str>,
    can_sign_in: bool,
    /// Agents and chats that go on after the sign-in.
    waiting_agents: usize,
    flow: Flow,
}

pub struct SignInDesk {
    core: Arc<Core>,
    limit: Duration,
    poll: Duration,
    /// The last sign-in of each account.
    flows: Mutex<HashMap<QuotaKey, watch::Sender<Flow>>>,
}

const MAX_CODE: usize = 4096;

impl SignInDesk {
    pub fn new(core: Arc<Core>, setup: SignInSetup) -> Arc<Self> {
        Arc::new(Self {
            core,
            limit: setup.limit,
            poll: setup.poll,
            flows: Mutex::default(),
        })
    }

    fn flow(&self, account: &QuotaKey) -> watch::Sender<Flow> {
        lock(&self.flows)
            .entry(account.clone())
            .or_default()
            .clone()
    }

    pub async fn status(&self, account: &QuotaKey) -> ApiResult<SignInStatus> {
        let login = self.core.login_of(account)?;
        let external = login.external();
        let waiting = self.core.engine.signed_out(account.clone());
        let waiting_agents = waiting.map_or(0, |s| s.agents);
        let signed_in = match (waiting_agents, external) {
            (0, None) => login.signed_in().await,
            (0, Some(_)) => None,
            _ => Some(false),
        };
        let flow = self.flow(account).borrow().clone();
        Ok(SignInStatus {
            quota: account.to_string(),
            harness: account.harness,
            signed_in,
            external,
            can_sign_in: external.is_none(),
            waiting_agents,
            flow,
        })
    }

    /// Starts the sign-in command of the harness, which opens the browser itself.
    pub fn start(self: &Arc<Self>, account: &QuotaKey) -> ApiResult<()> {
        let login = self.core.login_of(account)?;
        if let Some(external) = login.external() {
            return Err(ApiError::conflict(
                "sign_in_external",
                format!("{} is authenticated by {external}", account.harness),
            ));
        }
        let (commands, received) = mpsc::channel(4);
        {
            let mut flows = lock(&self.flows);
            // One at a time for a harness: Codex answers its browser on a fixed port.
            let runs = |(key, flow): (&QuotaKey, &watch::Sender<Flow>)| {
                key.harness == account.harness && flow.borrow().runs()
            };
            if flows.iter().any(runs) {
                return Err(ApiError::conflict(
                    "sign_in_running",
                    "a sign-in already runs",
                ));
            }
            flows
                .entry(account.clone())
                .or_default()
                .send_replace(Flow {
                    state: FlowState::Running,
                    commands: Some(commands),
                    ..Flow::default()
                });
        }
        match login.start_sign_in() {
            Ok(sign_in) => {
                tokio::spawn(Arc::clone(self).follow(account.clone(), sign_in, received));
                self.changed();
                Ok(())
            }
            Err(e) => {
                self.finish(account, FlowState::Failed);
                Err(ApiError::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "sign_in_failed",
                    e.to_string(),
                ))
            }
        }
    }

    /// Gives the CLI the code the site showed.
    pub async fn submit_code(&self, account: &QuotaKey, code: &str) -> ApiResult<()> {
        let code = code.trim();
        if code.is_empty() || code.len() > MAX_CODE || code.chars().any(char::is_control) {
            return Err(ApiError::invalid("invalid_code", "not a sign-in code"));
        }
        let commands = self.flow(account).borrow().commands.clone();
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
    pub async fn cancel(&self, account: &QuotaKey) {
        let flow = self.flow(account);
        let commands = flow.borrow().commands.clone();
        if let Some(commands) = commands {
            let _ = commands.send(Command::Cancel).await;
            let _ = flow.subscribe().wait_for(|flow| !flow.runs()).await;
        }
    }

    pub async fn cancel_all(&self) {
        let accounts: Vec<QuotaKey> = lock(&self.flows).keys().cloned().collect();
        for account in accounts {
            self.cancel(&account).await;
        }
    }

    /// Removes an account, once its sign-in is given up.
    pub async fn remove_account(&self, account: &QuotaKey) -> ApiResult<()> {
        self.cancel(account).await;
        self.core.remove_account(account).await?;
        lock(&self.flows).remove(account);
        Ok(())
    }

    fn changed(&self) {
        self.core.publish(Frame::SignInChanged);
    }

    fn finish(&self, account: &QuotaKey, state: FlowState) {
        self.flow(account).send_replace(Flow {
            state,
            ..Flow::default()
        });
        self.changed();
    }

    /// The running sign-in, to its end.
    async fn follow(
        self: Arc<Self>,
        account: QuotaKey,
        mut sign_in: SignIn,
        mut commands: mpsc::Receiver<Command>,
    ) {
        let deadline = tokio::time::Instant::now() + self.limit;
        let flow = self.flow(&account);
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
                    flow.send_modify(|flow| {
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
        self.core.look_at_sign_in(&account).await;
        if state == FlowState::Succeeded {
            self.core.engine.signed_in(account.clone());
            self.core.refresh_limits();
        }
        self.finish(&account, state);
    }

    /// While agents wait, looks for a sign-in done elsewhere (a terminal, another app).
    pub async fn watch(self: Arc<Self>) {
        let mut stop = self.core.subscribe_shutdown();
        let mut seen: HashMap<QuotaKey, Seen> = HashMap::new();
        loop {
            tokio::select! {
                _ = stop.wait_for(|stopped| *stopped) => return,
                () = tokio::time::sleep(self.poll) => {}
            }
            for account in self.core.accounts.with_login() {
                let seen = seen.entry(account.clone()).or_default();
                self.watch_one(&account, seen).await;
            }
        }
    }

    async fn watch_one(&self, account: &QuotaKey, seen: &mut Seen) {
        let waiting = self.core.engine.signed_out(account.clone());
        let agents = waiting.as_ref().map_or(0, |w| w.agents);
        if agents != seen.agents {
            seen.agents = agents;
            self.changed();
        }
        let Some(waiting) = waiting else {
            *seen = Seen::default();
            return;
        };
        if self.flow(account).borrow().runs() {
            return;
        }
        let Some(login) = self.core.accounts.login(account) else {
            return;
        };
        if signed_in_elsewhere(&login, waiting.since, seen).await {
            self.core.accounts.set_signed_in(account, Some(true));
            self.core.engine.signed_in(account.clone());
            *seen = Seen::default();
            self.changed();
        }
    }
}

async fn signed_in_elsewhere(account: &HarnessAccount, since: SystemTime, seen: &mut Seen) -> bool {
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

/// What the watch saw while agents wait.
#[derive(Default)]
struct Seen {
    agents: usize,
    since: Option<SystemTime>,
    /// The CLI said that nobody is signed in.
    signed_out: bool,
    renewed: bool,
}
