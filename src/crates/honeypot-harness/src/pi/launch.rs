//! Starting Pi with the extension, the tools and the settings of a session.

use std::path::Path;
use std::time::Duration;

use honeypot_core::ToolSelection;
use honeypot_core::capabilities::{hides_honeypot_tools, pi_tool};
use serde_json::{Map, Value, json};

use super::PiHarness;
use super::session::PiSession;
use crate::acp::session_mcp_servers;
use crate::{HarnessError, HarnessEvent, SessionSpec, install_skills, instructions, json_rpc};

/// The extension that asks HoneyPot before every tool.
const EXTENSION: &str = include_str!("honeypot.js");
const EXTENSION_FILE: &str = "honeypot.js";

/// The MCP servers, for the extension.
const SERVERS: &str = "HONEYPOT_PI_MCP_SERVERS";

/// Longest wait for the extension to say it is loaded. The first start of Pi may be slow.
const READY: Duration = Duration::from_secs(30);

/// `--tools` and `--exclude-tools`.
fn tool_args(selection: &ToolSelection) -> Vec<String> {
    let mut args = Vec::new();
    if let Some(allowed) = &selection.allow {
        // An `mcp__` entry would remove the tools of the other servers, HoneyPot's included.
        let names: Vec<&str> = allowed
            .iter()
            .filter(|tool| !tool.starts_with("mcp__"))
            .map(|tool| pi_tool(tool))
            .collect();
        if names.is_empty() {
            args.push("--no-builtin-tools".to_owned());
        } else {
            args.extend(["--tools".to_owned(), names.join(",")]);
        }
    }
    let mut denied = Vec::new();
    for tool in selection.denied() {
        if hides_honeypot_tools(tool) || tool.contains('(') {
            tracing::warn!(%tool, "Pi cannot remove this from an agent: ignored");
            continue;
        }
        match pi_tool(tool) {
            "bash" => denied.extend(["bash".to_owned(), "powershell".to_owned()]),
            // A whole server.
            name if name.starts_with("mcp__") && !name[5..].contains("__") => {
                denied.push(format!("{}__*", name.trim_end_matches(['*', '_'])));
            }
            name => denied.push(name.to_owned()),
        }
    }
    if !denied.is_empty() {
        args.extend(["--exclude-tools".to_owned(), denied.join(",")]);
    }
    args
}

/// The servers of the session, as `registerMcpServer` takes them.
fn servers(spec: &SessionSpec) -> Result<Value, HarnessError> {
    let pairs = |list: &Value| -> Value {
        let list = list.as_array().into_iter().flatten();
        let pair = |p: &Value| Some((p["name"].as_str()?.to_owned(), p["value"].clone()));
        Value::Object(list.filter_map(pair).collect())
    };
    let mut all = Map::new();
    for server in session_mcp_servers(spec).as_array().into_iter().flatten() {
        let name = server["name"].as_str().unwrap_or_default().to_owned();
        let config = if server["type"] == "sse" {
            return Err(HarnessError::Unsupported(format!(
                "the MCP server `{name}`: Pi does not support the `sse` type, use `http`"
            )));
        } else if server["url"].is_string() {
            json!({"url": server["url"], "headers": pairs(&server["headers"]),
                "exposure": "direct"})
        } else {
            json!({"command": server["command"], "args": server["args"],
                "env": pairs(&server["env"]), "exposure": "direct"})
        };
        all.insert(name, config);
    }
    Ok(Value::Object(all))
}

/// Writes the files of the session. Returns the flags of Pi.
fn prepare(spec: &SessionSpec, id: &str) -> Result<Vec<String>, HarnessError> {
    let folder = instructions::session_folder(spec, "Pi")?;
    let text = |path: &Path| path.to_string_lossy().into_owned();
    std::fs::create_dir_all(folder)?;
    let extension = folder.join(EXTENSION_FILE);
    std::fs::write(&extension, EXTENSION)?;
    let mut args = vec![
        "--extension".to_owned(),
        text(&extension),
        "--session-id".to_owned(),
        id.to_owned(),
    ];
    if let Some(file) = instructions::write(spec, folder)? {
        args.extend(["--append-system-prompt".to_owned(), text(&file)]);
    }
    let skills = folder.join("skills");
    install_skills(&spec.skills, &skills)?;
    for skill in &spec.skills {
        args.extend(["--skill".to_owned(), text(&skills.join(&skill.name))]);
    }
    args.extend(tool_args(&spec.tools));
    Ok(args)
}

impl PiHarness {
    /// A process whose extension is loaded.
    pub(super) async fn launch(&self, spec: &SessionSpec) -> Result<PiSession, HarnessError> {
        let id = spec.resume.clone();
        let id = id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let mut args = self.args.clone();
        args.extend(prepare(spec, &id)?);
        let mut process = spec.clone();
        process
            .env
            .insert(SERVERS.to_owned(), servers(spec)?.to_string());
        let (child, stdin, stdout) = json_rpc::spawn(&self.program, &args, &process)?;
        let mut session = PiSession::new(stdout, stdin, child, id);
        session.wait_for_extension().await?;
        Ok(session)
    }
}

impl PiSession {
    /// Without the extension Pi would run everything: it must say it is there.
    async fn wait_for_extension(&mut self) -> Result<(), HarnessError> {
        let failed = |why: String| Err(HarnessError::Spawn(why));
        let ready = async {
            loop {
                let Some(message) = self.rx.recv().await else {
                    let code = json_rpc::exit_code(Some(&mut self.child)).await;
                    let code = code.map_or_else(|| "?".to_owned(), |code| code.to_string());
                    return failed(format!("pi ended at start (code {code})"));
                };
                if message["statusKey"] == "honeypot" && message["statusText"] == "ready" {
                    return Ok(());
                }
                let ours = message["extensionPath"]
                    .as_str()
                    .is_some_and(|path| path.ends_with(EXTENSION_FILE));
                if message["type"] == "extension_error" && ours {
                    let error = message["error"].as_str().unwrap_or_default();
                    return failed(format!("the HoneyPot extension of Pi failed: {error}"));
                }
            }
        };
        tokio::time::timeout(READY, ready)
            .await
            .unwrap_or_else(|_| {
                Err(HarnessError::Spawn(
                    "pi did not load the HoneyPot extension, which asks for permissions".into(),
                ))
            })
    }

    /// Chooses the model and the effort of a session that is about to be used.
    pub(super) async fn open(&mut self, spec: &SessionSpec) -> Result<(), HarnessError> {
        let state = self.request(json!({"type": "get_state"})).await?;
        self.window = state["model"]["contextWindow"].as_u64();
        if spec.resume.is_some() && state["messageCount"] == 0 {
            tracing::warn!(session = %self.session_id, "Pi resumed an empty session");
        }
        if let Some(model) = &spec.model {
            self.set_model(model).await?;
        }
        if let Some(effort) = &spec.effort {
            self.set_effort(effort).await?;
        }
        self.events.push_front(HarnessEvent::SessionStarted {
            session_id: self.session_id.clone(),
        });
        Ok(())
    }

    pub(super) async fn set_model(&mut self, model: &str) -> Result<(), HarnessError> {
        let Some((provider, id)) = model.split_once('/') else {
            return Err(HarnessError::Unsupported(format!(
                "choose the model `{model}`: Pi names a model `provider/model`"
            )));
        };
        let command = json!({"type": "set_model", "provider": provider, "modelId": id});
        let model = self.request(command).await?;
        self.window = model["contextWindow"].as_u64();
        Ok(())
    }

    pub(super) async fn set_effort(&mut self, effort: &str) -> Result<(), HarnessError> {
        self.request(json!({"type": "set_thinking_level", "level": effort}))
            .await?;
        self.effort = Some(effort.to_owned());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn selection(allow: Option<&[&str]>, deny: &[&str]) -> ToolSelection {
        let strings = |l: &[&str]| l.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        ToolSelection {
            allow: allow.map(strings),
            deny: Some(strings(deny)),
        }
    }

    #[test]
    fn a_selection_becomes_flags() {
        assert!(tool_args(&ToolSelection::default()).is_empty());
        assert_eq!(
            tool_args(&selection(Some(&["Read", "Glob", "mcp__a__b"]), &[])),
            ["--tools", "read,find"]
        );
        assert_eq!(
            tool_args(&selection(Some(&[]), &[])),
            ["--no-builtin-tools"]
        );
        assert_eq!(
            tool_args(&selection(
                None,
                &["Bash", "mcp__a__b", "mcp__c", "*", "mcp__honeypot__x"]
            )),
            ["--exclude-tools", "bash,powershell,mcp__a__b,mcp__c__*"]
        );
    }

    #[test]
    fn servers_take_the_shape_of_pi() {
        let mut spec = SessionSpec {
            mcp_config: Some(json!({"mcpServers": {"honeypot": {"type": "http",
                "url": "http://127.0.0.1:1/mcp", "headers": {"Authorization": "Bearer x"}}}})),
            mcp_servers: vec![
                serde_json::from_str(r#"{"name": "f", "command": "npx", "env": {"A": "1"}}"#)
                    .unwrap(),
            ],
            ..SessionSpec::default()
        };
        assert_eq!(
            servers(&spec).unwrap(),
            json!({
                "honeypot": {"url": "http://127.0.0.1:1/mcp",
                    "headers": {"Authorization": "Bearer x"}, "exposure": "direct"},
                "f": {"command": "npx", "args": [], "env": {"A": "1"}, "exposure": "direct"},
            })
        );
        spec.mcp_servers = vec![
            serde_json::from_str(r#"{"name": "s", "type": "sse", "url": "http://x"}"#).unwrap(),
        ];
        assert!(servers(&spec).is_err());
    }
}
