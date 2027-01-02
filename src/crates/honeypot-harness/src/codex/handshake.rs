//! Saying hello to `codex app-server`, then opening or resuming a conversation.

use std::collections::{HashMap, HashSet, VecDeque};

use honeypot_process::SupervisedChild;
use serde_json::{Value, json};
use tokio::process::{ChildStdin, ChildStdout};
use tokio::sync::mpsc;

use super::no_tools::{self, NoTools};
use super::params;
use super::session::{CodexSession, STOP_GRACE};
use super::turns::Turn;
use crate::json_rpc::{self, Incoming, error_text, read_loop};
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
            child: Some(child),
            resuming: None,
            workdir: spec.workdir.clone(),
            no_tools: NoTools::of(spec),
            access: None,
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
            shown: String::new(),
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
        let mut params = params::thread(spec, &user);
        if let Some(access) = &self.access {
            access.thread_params(&mut params);
        }
        let opened = match self.request(method, params.clone()).await {
            Err(error) if self.no_tools.is_some() && !self.closed => {
                tracing::debug!(%error, "opening again without the recent settings");
                let params = no_tools::without_recent_settings(params);
                self.request(method, params).await?
            }
            opened => opened?,
        };
        if let Some(access) = &mut self.access {
            access.opened(&opened, &user)?;
        }
        self.thread_id = opened["thread"]["id"]
            .as_str()
            .ok_or_else(|| HarnessError::Spawn(format!("{method} returned no thread id")))?
            .to_owned();
        self.events.push_back(HarnessEvent::SessionStarted {
            session_id: self.thread_id.clone(),
        });
        Ok(())
    }

    fn begin_resume_for_access(&mut self) {
        let (harness, spec) = self
            .access
            .as_ref()
            .expect("managed Codex access")
            .resume(&self.thread_id);
        self.writer = None;
        self.reader_task.abort();
        let old = self.child.take();
        self.resuming = Some(Box::pin(async move {
            if let Some(mut child) = old {
                json_rpc::end(&mut child, Some(STOP_GRACE)).await;
            }
            let mut resumed = harness.launch(&spec).await?;
            resumed.open_thread(&spec).await?;
            if spec.resume.as_deref() != Some(resumed.thread_id.as_str()) {
                return Err(HarnessError::Spawn(
                    "codex resumed a different thread".into(),
                ));
            }
            Ok(resumed)
        }));
    }

    /// Start another process so Codex resolves access from the user's settings again.
    /// The queued input stays here until the resumed thread can take it.
    pub(super) async fn resume_for_access(&mut self) -> Result<(), HarnessError> {
        if self.resuming.is_none() {
            self.begin_resume_for_access();
        }
        let result = self.resuming.as_mut().expect("resume in progress").await;
        self.resuming = None;
        if result.is_err() {
            self.closed = true;
        }
        let mut resumed = result?;
        resumed
            .events
            .retain(|event| !matches!(event, HarnessEvent::SessionStarted { .. }));
        self.events.append(&mut resumed.events);
        resumed.events = std::mem::take(&mut self.events);
        resumed.unread = std::mem::take(&mut self.unread);
        resumed.usage = std::mem::take(&mut self.usage);
        resumed.limits = std::mem::take(&mut self.limits);
        resumed.settings = std::mem::take(&mut self.settings);
        if let (Some(previous), Some(access)) = (&self.access, &mut resumed.access) {
            access.want(previous.wanted());
            access.remember_settings(&resumed.settings);
        }
        *self = resumed;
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
