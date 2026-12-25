//! Saying hello to `codex app-server`, then opening or resuming a conversation.

use std::collections::{HashMap, HashSet, VecDeque};

use honeypot_process::SupervisedChild;
use serde_json::{Value, json};
use tokio::process::{ChildStdin, ChildStdout};
use tokio::sync::mpsc;

use super::no_tools::{self, NoTools};
use super::params;
use super::session::CodexSession;
use super::turns::Turn;
use crate::json_rpc::{Incoming, error_text, read_loop};
use crate::{HarnessError, HarnessEvent, LiveSettings, SessionSpec};

impl CodexSession {
    pub(super) async fn connect(
        stdout: ChildStdout,
        stdin: ChildStdin,
        child: SupervisedChild,
        spec: &SessionSpec,
    ) -> Result<Self, HarnessError> {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut session = Self {
            writer: Some(stdin),
            rx,
            reader_task: tokio::spawn(read_loop(stdout, tx)),
            child,
            workdir: spec.workdir.clone(),
            no_tools: NoTools::of(spec),
            thread_id: String::new(),
            next_id: 1,
            events: VecDeque::new(),
            turn: Turn::Idle,
            over: None,
            unread: VecDeque::new(),
            asked: None,
            settings: LiveSettings::default(),
            interrupting: false,
            approvals: HashMap::new(),
            changes: HashMap::new(),
            open_items: HashSet::new(),
            typing: Vec::new(),
            usage: Default::default(),
            limits: Default::default(),
            closed: false,
        };
        let client = json!({"name": "honeypot", "version": env!("CARGO_PKG_VERSION")});
        let mut hello = json!({"clientInfo": client});
        if session.no_tools.is_some() {
            // For the `environments` of its turns.
            hello["capabilities"] = json!({"experimentalApi": true});
        }
        session.request("initialize", hello).await?;
        session.write(&json!({"method": "initialized"})).await?;
        Ok(session)
    }

    pub(super) async fn open_thread(&mut self, spec: &SessionSpec) -> Result<(), HarnessError> {
        let user = if params::adds_to_user_settings(spec) {
            let cwd = (!spec.workdir.as_os_str().is_empty()).then_some(&spec.workdir);
            let mut answer = self.request("config/read", json!({"cwd": cwd})).await?;
            answer["config"].take()
        } else {
            Value::Null
        };
        let method = match spec.resume {
            Some(_) => "thread/resume",
            None => "thread/start",
        };
        let params = params::thread(spec, &user);
        let opened = match self.request(method, params.clone()).await {
            Err(error) if self.no_tools.is_some() && !self.closed => {
                tracing::debug!(%error, "opening again without the recent settings");
                let params = no_tools::without_recent_settings(params);
                self.request(method, params).await?
            }
            opened => opened?,
        };
        self.thread_id = opened["thread"]["id"]
            .as_str()
            .ok_or_else(|| HarnessError::Spawn(format!("{method} returned no thread id")))?
            .to_owned();
        self.events.push_back(HarnessEvent::SessionStarted {
            session_id: self.thread_id.clone(),
        });
        Ok(())
    }

    /// A request and its answer. What comes in between is handled as usual.
    pub(super) async fn request(
        &mut self,
        method: &str,
        params: Value,
    ) -> Result<Value, HarnessError> {
        let failed = |why: String| HarnessError::Spawn(format!("{method}: {why}"));
        let id = self
            .ask(method, params)
            .await
            .map_err(|e| failed(e.to_string()))?;
        loop {
            match self.rx.recv().await.unwrap_or(Incoming::Closed) {
                Incoming::Closed => {
                    self.handle(Incoming::Closed).await;
                    return Err(failed("codex exited".into()));
                }
                Incoming::Response { id: other, result } if other == json!(id) => {
                    return result.map_err(|e| failed(error_text(&e)));
                }
                message => self.handle(message).await,
            }
        }
    }
}
