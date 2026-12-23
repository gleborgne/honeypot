//! Opening a session: `initialize`, then a new, loaded or resumed session.

use std::collections::{HashMap, VecDeque};

use honeypot_process::SupervisedChild;
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc;

use super::{AcpOptions, AcpSession, session_mcp_servers};
use crate::json_rpc::{Incoming, error_text, read_loop};
use crate::{HarnessError, HarnessEvent, SessionSpec};

const PROTOCOL_VERSION: u64 = 1;

impl AcpSession {
    /// Performs `initialize` then `session/new` (or `session/load` when `spec.resume`
    /// is set). `child`, when given, is the supervised agent process (see
    /// [`honeypot_process`]): its whole tree is killed on [`HarnessSession::stop`] (and on
    /// drop), and it is queried for its exit code. Tests pass `None` with in-memory streams.
    pub async fn connect(
        reader: impl AsyncRead + Send + Unpin + 'static,
        writer: impl AsyncWrite + Send + Unpin + 'static,
        child: Option<SupervisedChild>,
        spec: &SessionSpec,
    ) -> Result<Self, HarnessError> {
        Self::connect_with(reader, writer, child, spec, AcpOptions::default()).await
    }

    /// [`AcpSession::connect`] for an agent that needs [`AcpOptions`].
    pub async fn connect_with(
        reader: impl AsyncRead + Send + Unpin + 'static,
        writer: impl AsyncWrite + Send + Unpin + 'static,
        child: Option<SupervisedChild>,
        spec: &SessionSpec,
        options: AcpOptions,
    ) -> Result<Self, HarnessError> {
        let (tx, rx) = mpsc::unbounded_channel();
        let reader_task = tokio::spawn(read_loop(reader, tx));
        let mut session = Self {
            writer: Box::new(writer),
            rx,
            reader_task,
            child,
            session_id: String::new(),
            next_id: 1,
            events: VecDeque::new(),
            turn: None,
            queued: VecDeque::new(),
            message_buf: String::new(),
            permissions: HashMap::new(),
            calls: Vec::new(),
            offered: Value::Null,
            closed: false,
            system_prompt: None,
            images: false,
            options,
            turn_active: false,
            interrupting: false,
            commands: Vec::new(),
        };
        session.handshake(spec).await?;
        Ok(session)
    }

    async fn handshake(&mut self, spec: &SessionSpec) -> Result<(), HarnessError> {
        let init = self
            .request(
                "initialize",
                json!({
                    "protocolVersion": PROTOCOL_VERSION,
                    "clientCapabilities": {
                        "fs": { "readTextFile": false, "writeTextFile": false },
                        "terminal": false
                    },
                    "clientInfo": { "name": "honeypot", "version": env!("CARGO_PKG_VERSION") }
                }),
                true,
            )
            .await?;
        let capabilities = &init["agentCapabilities"];
        self.images = capabilities["promptCapabilities"]["image"] == true;
        let servers = session_mcp_servers(spec);
        if self.options.needs_http_mcp
            && capabilities["mcpCapabilities"]["http"] != true
            && servers
                .as_array()
                .into_iter()
                .flatten()
                .any(|s| s["type"] == "http")
        {
            return Err(HarnessError::Unsupported(
                "MCP servers over HTTP: the agent does not declare mcpCapabilities.http, \
                 which HoneyPot's tools need"
                    .into(),
            ));
        }

        let mut params = json!({"cwd": spec.workdir, "mcpServers": servers});
        if !spec.additional_dirs.is_empty() {
            params["additionalDirectories"] = json!(spec.additional_dirs);
        }
        if let Some(meta) = &self.options.meta {
            params["_meta"] = meta.clone();
        }
        let opened = if let Some(resume) = &spec.resume {
            let method = self.options.resume.method(capabilities).ok_or_else(|| {
                HarnessError::Unsupported("the agent cannot resume a session".into())
            })?;
            params["sessionId"] = json!(resume);
            self.session_id = resume.clone();
            // History replay arrives as session/update notifications: dropped.
            self.request(method, params, true).await?
        } else {
            let result = self.request("session/new", params, false).await?;
            self.session_id = result
                .get("sessionId")
                .and_then(Value::as_str)
                .ok_or_else(|| HarnessError::Spawn("session/new returned no sessionId".into()))?
                .to_owned();
            self.system_prompt = spec.system_prompt.clone();
            result
        };
        for (id, value) in self.options.config.clone() {
            let params = json!({"sessionId": self.session_id, "configId": id, "value": value});
            self.request("session/set_config_option", params, false)
                .await?;
        }
        self.choose_settings(&opened).await?;
        self.events.push_back(HarnessEvent::SessionStarted {
            session_id: self.session_id.clone(),
        });
        Ok(())
    }

    /// Request/response used during the handshake.
    pub(super) async fn request(
        &mut self,
        method: &str,
        params: Value,
        drop_updates: bool,
    ) -> Result<Value, HarnessError> {
        let id = self.next_id;
        self.next_id += 1;
        self.write(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await
            .map_err(|e| HarnessError::Spawn(format!("{method}: {e}")))?;
        loop {
            match self.rx.recv().await {
                None | Some(Incoming::Closed) => {
                    return Err(HarnessError::Spawn(format!("agent exited during {method}")));
                }
                Some(Incoming::Response { id: rid, result }) if rid == json!(id) => {
                    return result
                        .map_err(|e| HarnessError::Spawn(format!("{method}: {}", error_text(&e))));
                }
                Some(msg) => self.handle_incoming(msg, drop_updates).await,
            }
        }
    }
}
