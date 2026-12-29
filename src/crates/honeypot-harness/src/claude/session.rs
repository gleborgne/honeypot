//! A running `claude`: what goes to its stdin, what comes from its stdout, and when a turn is
//! really over.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use honeypot_process::{SpawnSpec, SupervisedChild};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::ChildStdin;
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::artifacts;
use super::background::starts_a_turn;
use super::control::{Answer, Control, control_response, is_own_turn, is_result};
use super::suggestion::suggestion;
use super::{
    ClaudeConfig, StreamParser, env_is_set, external_auth, is_replayed_user_message, is_yes,
    signed_out, user_content,
};
use crate::{
    HarnessError, HarnessEvent, HarnessSession, LiveSettings, MidTurn, PermissionDecision,
    SessionSpec, TokenUsage, UserMessage,
};

/// What a Claude process gets to exit after the end of its stdin, before it is killed. It may
/// be renewing its sign-in: killed then, it could lose it.
const STOP_GRACE: Duration = Duration::from_secs(5);

const STDERR_TAIL_LINES: usize = 20;

pub(super) struct ClaudeSession {
    /// Absent once the session is dropped.
    child: Option<SupervisedChild>,
    stdin: Option<ChildStdin>,
    lines: mpsc::UnboundedReceiver<String>,
    parser: StreamParser,
    external_auth: bool,
    control: Control,
    pending: VecDeque<HarnessEvent>,
    /// Lines read while the end of the turn was over, before the next one.
    early: VecDeque<String>,
    /// What the human may answer to the last turn.
    suggestion: Option<String>,
    suggests: bool,
    /// The window of the context was asked for, for the model in use.
    window_asked: bool,
    session_id: Option<String>,
    /// Waiting for a `send`: no turn in flight.
    idle: bool,
    exited: bool,
    stderr_tail: Arc<Mutex<VecDeque<String>>>,
    mcp_file: Option<PathBuf>,
    /// See [`ClaudeConfig::mid_turn_grace`].
    grace: Duration,
    /// See [`ClaudeConfig::background_wait`].
    background_wait: Duration,
    /// Messages written to stdin, and how many of them Claude replayed (read).
    sent: u64,
    acked: u64,
    /// Claude tells which messages it read.
    replayed: bool,
    /// Claude said or did something: it read the first message at least.
    heard: bool,
    /// Messages sent during the current turn.
    mid_turn_sends: u64,
    held: Option<Held>,
    spent: Spent,
}

/// What the current turn cost so far. Claude counts each of its own turns apart, and several of
/// them may make one of ours (see [`Held`]).
#[derive(Debug, Clone, Copy, Default)]
enum Spent {
    #[default]
    Nothing,
    Tokens(TokenUsage),
    /// One of Claude's turns came without figures: a sum without it would be wrong.
    Unknown,
}

impl Spent {
    /// Adds a turn of Claude, and gives the cost since the last [`HarnessSession::send`] to an
    /// idle session.
    fn add(&mut self, usage: Option<TokenUsage>) -> Option<TokenUsage> {
        *self = match (*self, usage) {
            (Self::Nothing, Some(usage)) => Self::Tokens(usage),
            (Self::Tokens(before), Some(usage)) => Self::Tokens(before.plus(usage)),
            (Self::Unknown, _) | (_, None) => Self::Unknown,
        };
        match self {
            Self::Tokens(usage) => usage.counted(),
            _ => None,
        }
    }
}

/// A turn end which may not be the last one: a message sent during the turn may start another
/// one, and so does a background command when it ends.
struct Held {
    completion: HarnessEvent,
    /// Nothing started by then: the turn is over.
    until: Instant,
    /// It waits for commands, and not only for a sign that a message was read.
    commands: bool,
}

impl ClaudeSession {
    /// Starts the process. `mcp_file` is removed with the session.
    pub(super) fn open(
        config: &ClaudeConfig,
        spec: &SessionSpec,
        args: Vec<OsString>,
        mcp_file: Option<PathBuf>,
    ) -> Result<Self, HarnessError> {
        let spawn = SpawnSpec::new(&config.binary).args(args).cwd(&spec.workdir);
        let mut spawn = artifacts::ask_first(artifacts::turn_on(spawn, spec));
        for (k, v) in &spec.env {
            spawn = spawn.env(k, v);
        }
        let mut child = match SupervisedChild::spawn(&spawn) {
            Ok(c) => c,
            Err(e) => {
                if let Some(f) = &mcp_file {
                    let _ = std::fs::remove_file(f);
                }
                return Err(HarnessError::Spawn(e.to_string()));
            }
        };

        let stdout = child.stdout.take().ok_or(HarnessError::Closed)?;
        let stderr = child.stderr.take().ok_or(HarnessError::Closed)?;
        let stdin = child.stdin.take();

        let (tx, lines) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            let mut reader = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = reader.next_line().await {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let stderr_tail = Arc::new(Mutex::new(VecDeque::new()));
        let tail = Arc::clone(&stderr_tail);
        tokio::spawn(async move {
            let mut reader = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = reader.next_line().await {
                tracing::debug!(%line, "claude stderr");
                if let Ok(mut t) = tail.lock() {
                    if t.len() == STDERR_TAIL_LINES {
                        t.pop_front();
                    }
                    t.push_back(line);
                }
            }
        });

        let external = external_auth(|name| {
            spec.env
                .get(name)
                .map_or_else(|| env_is_set(name), |v| is_yes(v))
        })
        .is_some();
        Ok(Self {
            child: Some(child),
            stdin,
            lines,
            parser: StreamParser::new().external_auth(external),
            external_auth: external,
            control: Control::default(),
            pending: VecDeque::new(),
            early: VecDeque::new(),
            suggestion: None,
            suggests: spec.suggests,
            window_asked: false,
            session_id: None,
            idle: true,
            exited: false,
            stderr_tail,
            mcp_file,
            grace: config.mid_turn_grace,
            background_wait: config.background_wait,
            sent: 0,
            acked: 0,
            replayed: false,
            heard: false,
            mid_turn_sends: 0,
            held: None,
            spent: Spent::Nothing,
        })
    }

    /// Whether a message sent during the turn may still be unread when a turn ends.
    fn may_start_another_turn(&self) -> bool {
        self.not_read() > 0
    }

    /// Messages Claude has not read, as far as it told.
    fn not_read(&self) -> u64 {
        if self.replayed {
            self.sent.saturating_sub(self.acked)
        } else {
            self.mid_turn_sends
        }
    }

    async fn write(&mut self, lines: &str) -> Result<(), HarnessError> {
        let stdin = self.stdin.as_mut().ok_or(HarnessError::Closed)?;
        stdin
            .write_all(lines.as_bytes())
            .await
            .map_err(|_| HarnessError::Closed)?;
        stdin.flush().await.map_err(|_| HarnessError::Closed)
    }

    async fn on_control_response(&mut self, response: &Value) {
        match self.control.answer(response) {
            Answer::Noted => self.finish_interrupt(),
            Answer::Window(window) => self.pending.extend(self.parser.set_limit(Some(window))),
            Answer::SettingsRefused(message) => self
                .pending
                .push_back(HarnessEvent::SettingsRefused { message }),
            Answer::InterruptRefused => {
                // The only way left to stop the turn: the caller resumes the session.
                let _ = self.stop().await;
                self.pending.push_back(HarnessEvent::Exited { code: None });
            }
        }
    }

    /// Reports the interruption once it is complete. Claude dropped what it had not read.
    fn finish_interrupt(&mut self) {
        if !self.control.take_interrupted() {
            return;
        }
        let unread = usize::try_from(self.not_read()).unwrap_or(usize::MAX);
        self.acked = self.sent;
        self.mid_turn_sends = 0;
        self.held = None;
        self.idle = true;
        self.pending.push_back(HarnessEvent::TurnStopped { unread });
    }

    /// What Claude is told before its stdin closes: without it, it would finish the turn.
    fn farewell(&mut self) -> String {
        if self.idle || self.exited {
            String::new()
        } else {
            self.control.interrupt(false)
        }
    }

    /// Keeps a turn end until it is sure that no other turn follows.
    fn hold(&mut self, completion: HarnessEvent) {
        // What was not read first: Claude reads it at once, while a command may be long.
        let commands = !self.may_start_another_turn();
        let wait = if commands {
            self.background_wait
        } else {
            self.grace
        };
        self.held = Some(Held {
            completion,
            until: Instant::now() + wait,
            commands,
        });
    }

    /// The next stdout line. While a turn end is held, silence releases it.
    async fn next_line(&mut self) -> Option<Result<String, HarnessEvent>> {
        loop {
            if let Some(line) = self.early.pop_front() {
                return Some(Ok(line));
            }
            let Some(held) = &self.held else {
                return self.lines.recv().await.map(Ok);
            };
            // A caller may give up on this wait and ask again: the instant stays.
            if let Ok(line) = tokio::time::timeout_at(held.until, self.lines.recv()).await {
                return line.map(Ok);
            }
            let held = self.held.take()?;
            self.mid_turn_sends = 0;
            self.acked = self.sent;
            if held.commands || self.parser.background().is_empty() {
                return Some(Err(held.completion));
            }
            self.hold(held.completion);
        }
    }

    /// The last command ended: Claude says something about it, or never will.
    fn on_background_change(&mut self, before: usize) {
        if before > 0
            && self.parser.background().is_empty()
            && let Some(held) = self.held.as_mut().filter(|held| held.commands)
        {
            held.until = Instant::now() + self.grace;
        }
    }

    async fn on_stdout_closed(&mut self) {
        let code = match &mut self.child {
            Some(child) => child.wait().await.ok().and_then(|s| s.code()),
            None => None,
        };
        // After the wait: a caller that gives up during it asks again, and gets the end.
        self.exited = true;
        if code != Some(0) {
            let tail = self
                .stderr_tail
                .lock()
                .map(|t| t.iter().cloned().collect::<Vec<_>>().join("\n"))
                .unwrap_or_default();
            if signed_out::stderr_is_signed_out(&tail, self.external_auth) {
                self.pending
                    .push_back(HarnessEvent::SignedOut { message: tail });
            } else if !tail.is_empty() {
                self.pending.push_back(HarnessEvent::Error {
                    message: format!("claude exited with {code:?}: {tail}"),
                });
            }
        }
        self.pending.push_back(HarnessEvent::Exited { code });
    }
}

#[async_trait]
impl HarnessSession for ClaudeSession {
    fn session_id(&self) -> Option<&str> {
        self.session_id.as_deref()
    }

    fn mid_turn(&self) -> MidTurn {
        MidTurn::Deliver
    }

    fn accepts_images(&self) -> bool {
        true
    }

    async fn send(&mut self, message: UserMessage) -> Result<(), HarnessError> {
        let message = serde_json::json!({
            "type": "user",
            "message": { "role": "user", "content": user_content(&message) },
            "parent_tool_use_id": null,
        });
        let mut line = message.to_string();
        line.push('\n');
        if !self.window_asked {
            line.push_str(&self.control.ask_window());
        }
        self.write(&line).await?;
        self.window_asked = true;
        self.sent += 1;
        // It answered the turn before this message.
        self.suggestion = None;
        if self.idle {
            self.mid_turn_sends = 0;
            self.spent = Spent::Nothing;
        } else {
            self.mid_turn_sends += 1;
        }
        self.idle = false;
        Ok(())
    }

    async fn next_event(&mut self) -> Option<HarnessEvent> {
        loop {
            if let Some(event) = self.pending.pop_front() {
                return Some(event);
            }
            if self.exited || self.idle {
                return None;
            }
            let line = match self.next_line().await {
                Some(Ok(line)) => line,
                Some(Err(completed)) => {
                    // Silence after a held turn end: the message was read in that turn.
                    self.idle = true;
                    return Some(completed);
                }
                None => {
                    if let Some(completed) = self.held.take() {
                        self.pending.push_back(completed.completion);
                    }
                    self.on_stdout_closed().await;
                    continue;
                }
            };
            if let Some(text) = suggestion(&line) {
                self.suggestion = Some(text);
                continue;
            }
            if let Some(response) = control_response(&line) {
                self.on_control_response(&response).await;
                continue;
            }
            if self.held.is_some() && starts_a_turn(&line) {
                // For the unread message, or about a command that ended: the turn goes on.
                self.held = None;
                self.mid_turn_sends = 0;
            }
            if is_result(&line) {
                // A guess that came late was about the turn before.
                self.suggestion = None;
            }
            if is_replayed_user_message(&line) {
                self.acked += 1;
                self.replayed = true;
                self.control.turn(true);
            }
            if self.control.interrupting() && is_result(&line) {
                // However this turn ended, it is the one that was stopped.
                let events = self.parser.parse_line(&line);
                self.pending.extend(
                    events
                        .into_iter()
                        .filter(|e| matches!(e, HarnessEvent::ContextUse { .. })),
                );
                self.control.turn(false);
                self.finish_interrupt();
                continue;
            }
            let commands = self.parser.background().len();
            let events = self.parser.parse_line(&line);
            self.on_background_change(commands);
            for mut event in events {
                if let HarnessEvent::TurnCompleted { usage } = &mut event {
                    *usage = self.spent.add(*usage);
                }
                self.heard |= matches!(
                    event,
                    HarnessEvent::Message { .. }
                        | HarnessEvent::ToolCall { .. }
                        | HarnessEvent::TurnCompleted { .. }
                );
                match &event {
                    HarnessEvent::SessionStarted { session_id } => {
                        if self.session_id.as_deref() == Some(session_id) {
                            continue;
                        }
                        self.session_id = Some(session_id.clone());
                    }
                    // Claude has yet to read a message: the turn of that one comes next.
                    HarnessEvent::TurnCompleted { .. }
                        if self.sent > self.acked && is_own_turn(&line) =>
                    {
                        continue;
                    }
                    HarnessEvent::TurnCompleted { .. }
                        if self.may_start_another_turn()
                            || !self.parser.background().is_empty() =>
                    {
                        self.hold(event);
                        continue;
                    }
                    HarnessEvent::TurnCompleted { .. }
                    | HarnessEvent::QuotaExhausted { .. }
                    | HarnessEvent::SignedOut { .. } => {
                        self.idle = true;
                        self.mid_turn_sends = 0;
                        if self.control.take_unanswered() {
                            self.pending.push_back(HarnessEvent::SettingsRefused {
                                message: "no answer".into(),
                            });
                        }
                    }
                    _ => {}
                }
                self.pending.push_back(event);
            }
        }
    }

    async fn reply_suggestion(&mut self) -> Option<String> {
        if !self.suggests || !self.idle || !self.pending.is_empty() {
            return None;
        }
        loop {
            if let Some(text) = self.suggestion.take() {
                return Some(text);
            }
            let line = self.lines.recv().await?;
            match suggestion(&line) {
                Some(text) => self.suggestion = Some(text),
                // For the next turn, or for `next_event`.
                None => self.early.push_back(line),
            }
        }
    }

    async fn answer_permission(
        &mut self,
        request_id: &str,
        _decision: PermissionDecision,
    ) -> Result<(), HarnessError> {
        Err(HarnessError::Unsupported(format!(
            "cannot answer permission request `{request_id}` through the Claude session: \
             Claude Code permissions go through the HoneyPot MCP tool \
             (`--permission-prompt-tool`), which the engine answers there"
        )))
    }

    async fn interrupt(&mut self) -> Result<(), HarnessError> {
        if self.idle || self.exited || self.control.interrupting() {
            return Ok(());
        }
        let mut lines = String::new();
        if self.held.is_some() {
            // The agent only waits for them: they are what there is to stop.
            for command in self.parser.background() {
                lines.push_str(&self.control.stop_task(&command));
            }
        }
        lines.push_str(&self.control.interrupt(self.held.is_some()));
        self.write(&lines).await
    }

    async fn configure(&mut self, settings: LiveSettings) -> Result<(), HarnessError> {
        let mut lines = self.control.configure(&settings)?;
        if settings.model.is_some() {
            // Each model has its own window.
            self.parser.set_limit(None);
            lines.push_str(&self.control.ask_window());
            self.window_asked = true;
        }
        self.write(&lines).await
    }

    fn unread(&self) -> usize {
        let unread = if self.replayed || self.heard {
            self.not_read()
        } else {
            // Nothing tells that it read anything, except a turn that was stopped.
            self.sent.saturating_sub(self.acked)
        };
        usize::try_from(unread).unwrap_or(usize::MAX)
    }

    async fn stop(&mut self) -> Result<(), HarnessError> {
        let farewell = self.farewell();
        let stdin = self.stdin.take();
        if let Some(child) = &mut self.child {
            // The task that reads its output still runs: `lines` is open.
            child
                .stop_gently(stdin, farewell.as_bytes(), STOP_GRACE)
                .await;
            let _ = child.wait().await;
        }
        self.exited = true;
        self.pending.clear();
        self.held = None;
        Ok(())
    }
}

impl Drop for ClaudeSession {
    fn drop(&mut self) {
        // An abandoned session (cancelled run, lost caller) ends as gently as a stopped one,
        // without a caller. `SupervisedChild::drop` kills what is left.
        if let Some(mut child) = self.child.take().filter(|_| !self.exited) {
            let farewell = self.farewell();
            let stdin = self.stdin.take();
            let (_, closed) = mpsc::unbounded_channel();
            let lines = std::mem::replace(&mut self.lines, closed);
            honeypot_process::stop_in_background(async move {
                child
                    .stop_gently(stdin, farewell.as_bytes(), STOP_GRACE)
                    .await;
                drop(lines);
            });
        }
        if let Some(path) = &self.mcp_file {
            let _ = std::fs::remove_file(path);
        }
    }
}
