//! Connector of any agent that speaks ACP: `harness: acp` with the `command` that starts it
//! (`goose acp`, `gemini --acp`…). The protocol lives in [`crate::acp`].
//!
//! # What HoneyPot can hold back
//!
//! An ACP agent runs its own tools and asks (`session/request_permission`) when it wants to:
//! HoneyPot judges what it is asked, and sees the rest only once it is done. How much an agent
//! asks is a setting of that agent. [`crate::opencode`] and [`crate::antigravity`] are made to
//! ask for everything; here nothing is known of the agent.
//!
//! # Names of the tools
//!
//! ACP gives a call a `title` for the human and a `kind`, not the name of a tool. [`KindTools`]
//! turns the kind into the words of the permission policy, and only when the fields that the
//! policy judges are there: any other call keeps its title after `ACP: `, a name the policy does
//! not know, so the human is asked.
//!
//! | `kind` | Policy | Needs |
//! |---|---|---|
//! | `execute` | `Shell` | `command` |
//! | `read` | `Read` | one path |
//! | `edit` | `Edit` | one path |
//! | `search` | `Grep` | a path or a pattern, and no web query |
//! | `fetch` | `WebFetch` | `url` |
//!
//! `Shell` is a command line whose shell is not known.
//!
//! # Options
//!
//! `mcp_servers` go through `session/new`. The model and the effort are looked up in the options
//! the agent offers. The system prompt goes before the first message. `skills`, `tools` and
//! `user_settings: false` have no equivalent.

use std::collections::BTreeSet;
use std::sync::Arc;

use async_trait::async_trait;
use honeypot_core::command_line::split_command;
use honeypot_core::{HarnessKind, SessionControls, SlashCommand, ToolSelection};
use serde_json::{Value, json};

use crate::acp::tool_names::{is_honeypot_tool, is_plain, mcp_tool, server_names};
use crate::acp::{self, AcpOptions, ResumeMethod, ToolTranslator};
use crate::commands::Question;
use crate::{Harness, HarnessError, HarnessSession, OwnMeans, SessionSpec};

/// Starts the agent named by [`SessionSpec::command`].
#[derive(Debug, Clone, Default)]
pub struct AcpAgentHarness;

impl AcpAgentHarness {
    pub fn new() -> Self {
        Self
    }
}

fn command_of(spec: &SessionSpec) -> Result<(String, Vec<String>), HarnessError> {
    let words = spec.command.as_deref().and_then(split_command);
    let mut words = words.unwrap_or_default().into_iter();
    let program = words.next().ok_or_else(|| {
        HarnessError::Spawn("the agent has no `command` to start (harness `acp`)".into())
    })?;
    Ok((program, words.collect()))
}

fn options(spec: &SessionSpec) -> AcpOptions {
    AcpOptions {
        resume: ResumeMethod::Declared,
        tools: Some(Arc::new(KindTools {
            servers: server_names(spec),
        })),
        model: spec.model.clone(),
        effort: spec.effort.clone(),
        needs_http_mcp: true,
        ..AcpOptions::default()
    }
}

#[async_trait]
impl Harness for AcpAgentHarness {
    fn kind(&self) -> HarnessKind {
        HarnessKind::Acp
    }

    fn own_means(&self, _tools: &ToolSelection) -> OwnMeans {
        // A plan is optional in ACP.
        OwnMeans {
            plan: false,
            permissions: true,
        }
    }

    fn controls(&self) -> SessionControls {
        acp::CONTROLS
    }

    async fn start(&self, spec: SessionSpec) -> Result<Box<dyn HarnessSession>, HarnessError> {
        let (program, args) = command_of(&spec)?;
        let session = acp::launch(&program, &args, &spec, options(&spec)).await?;
        Ok(Box::new(session))
    }

    async fn commands(&self, spec: SessionSpec) -> Result<Vec<SlashCommand>, HarnessError> {
        let (program, args) = command_of(&spec)?;
        let question = Question::new(spec);
        acp::commands::list(&program, &args, &question.spec, options(&question.spec)).await
    }
}

/// Reads a tool call by its `kind`.
#[derive(Debug)]
pub(crate) struct KindTools {
    pub servers: Vec<String>,
}

impl KindTools {
    /// The tool of an MCP server. Its usual spellings: `mcp__s__t`, `s__t`, `s_t`, `s/t`, `s.t`,
    /// and `t (s MCP Server)`.
    fn mcp_name(&self, title: &str) -> Option<String> {
        mcp_tool(title, &self.servers, &["__", "_", "/", "."]).or_else(|| {
            let (tool, rest) = title.split_once(" (")?;
            let server = rest.strip_suffix(" MCP Server)")?;
            let known = is_plain(tool) && self.servers.iter().any(|s| s == server);
            known.then(|| format!("mcp__{server}__{tool}"))
        })
    }
}

/// Fields that name the file of a call.
const PATHS: [&str; 6] = [
    "file_path",
    "filePath",
    "path",
    "absolute_path",
    "abs_path",
    "filename",
];

/// The files of a call: those it shows (`locations`, `diff` blocks), else those of its input.
fn files_of(call: &Value) -> BTreeSet<&str> {
    let list = |key: &str| call[key].as_array().into_iter().flatten();
    let shown: BTreeSet<&str> = list("locations")
        .chain(list("content").filter(|block| block["type"] == "diff"))
        .filter_map(|entry| entry["path"].as_str())
        .collect();
    if !shown.is_empty() {
        return shown;
    }
    let input = &call["rawInput"];
    PATHS.iter().filter_map(|key| input[key].as_str()).collect()
}

/// The command line of a call: one string, or a program and its arguments.
fn command_line(input: &Value) -> Option<Value> {
    let command = ["command", "cmd"].iter().find_map(|key| input.get(key))?;
    let args = input.get("args").and_then(Value::as_array);
    match (command, args) {
        (Value::String(line), None) => Some(json!(line)),
        (Value::String(program), Some(args)) => {
            let words = std::iter::once(json!(program)).chain(args.iter().cloned());
            Some(words.collect())
        }
        (Value::Array(_), None) => Some(command.clone()),
        _ => None,
    }
}

impl ToolTranslator for KindTools {
    fn translate(&self, call: &Value) -> (String, Value) {
        let text = |key: &str| call[key].as_str().filter(|t| !t.trim().is_empty());
        let title = text("title")
            .or_else(|| text("name"))
            .or_else(|| text("kind"));
        let title = title.unwrap_or("tool");
        let raw = &call["rawInput"];
        let kind = text("kind").unwrap_or("other");
        if matches!(kind, "other" | "read" | "search" | "think")
            && let Some(tool) = self.mcp_name(title)
        {
            return (tool, raw.clone());
        }
        let mut input = match raw {
            Value::Object(_) => raw.clone(),
            Value::Null => json!({}),
            other => json!({ "input": other }),
        };
        let files = files_of(call);
        let file = files.first().filter(|_| files.len() == 1);
        let tool = match (kind, file) {
            ("read" | "edit" | "search", None) if has_other_place(raw) => None,
            ("execute", _) => command_line(raw).map(|line| {
                input["command"] = line;
                "Shell"
            }),
            ("read" | "edit", Some(file)) => {
                input["file_path"] = json!(file);
                Some(if kind == "read" { "Read" } else { "Edit" })
            }
            ("search", file) if raw["query"].is_null() && raw["url"].is_null() => {
                if let Some(file) = file {
                    input["file_path"] = json!(file);
                }
                (file.is_some() || raw["pattern"].is_string()).then_some("Grep")
            }
            ("fetch", _) if raw["url"].is_string() => Some("WebFetch"),
            _ => None,
        };
        if let Some("Edit") = tool
            && let Some(blocks) = call["content"].as_array()
            && let Some(diff) = blocks.iter().find(|b| b["type"] == "diff")
        {
            input["old_string"] = json!(diff["oldText"].as_str().unwrap_or_default());
            input["new_string"] = json!(diff["newText"].as_str().unwrap_or_default());
        }
        match tool {
            Some(tool) => (tool.to_owned(), input),
            None => (unknown(title), raw.clone()),
        }
    }

    fn pre_approved(&self, tool: &str, _input: &Value) -> bool {
        is_honeypot_tool(tool)
    }
}

/// A title the policy must not take for one of its tools: `Read` alone says nothing of what is
/// read. The mark comes first, so that no rule on `mcp__…` matches either.
fn unknown(title: &str) -> String {
    format!("ACP: {title}")
}

/// Whether the input names a place under a field this file does not know: the policy would judge
/// the call without it.
fn has_other_place(input: &Value) -> bool {
    let place = |key: &str| {
        let key = key.to_ascii_lowercase();
        ["path", "dir", "file", "folder", "root", "cwd"]
            .iter()
            .any(|word| key.contains(word))
    };
    input.as_object().is_some_and(|fields| {
        fields
            .iter()
            .any(|(key, value)| !PATHS.contains(&key.as_str()) && !value.is_null() && place(key))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tools() -> KindTools {
        KindTools {
            servers: vec!["github".into(), "honeypot".into()],
        }
    }

    fn name(call: Value) -> String {
        tools().translate(&call).0
    }

    #[test]
    fn a_kind_becomes_a_tool_of_the_policy() {
        let (tool, input) = tools().translate(&json!({"kind": "execute", "title": "`git status`",
            "rawInput": {"command": "git", "args": ["status"]}}));
        assert_eq!(tool, "Shell");
        assert_eq!(input["command"], json!(["git", "status"]));

        let (tool, input) = tools().translate(&json!({"kind": "edit", "title": "Edit a.rs",
            "locations": [{"path": "/w/a.rs", "line": 3}, {"path": "/w/a.rs", "line": 9}],
            "content": [{"type": "diff", "path": "/w/a.rs", "oldText": "x", "newText": "y"}],
            "rawInput": {"path": "a.rs"}}));
        assert_eq!(tool, "Edit");
        assert_eq!(input["file_path"], "/w/a.rs");
        assert_eq!(
            (&input["old_string"], &input["new_string"]),
            (&json!("x"), &json!("y"))
        );

        let read = json!({"kind": "read", "title": "Read", "rawInput": {"filePath": "/w/a"}});
        assert_eq!(name(read), "Read");
        let search = json!({"kind": "search", "title": "x", "rawInput": {"pattern": "fn"}});
        assert_eq!(name(search), "Grep");
        let fetch = json!({"kind": "fetch", "title": "x", "rawInput": {"url": "https://a"}});
        assert_eq!(name(fetch), "WebFetch");
    }

    #[test]
    fn a_call_the_policy_cannot_judge_keeps_an_unknown_name() {
        for call in [
            json!({"kind": "execute", "title": "Bash"}),
            json!({"kind": "read", "title": "Read"}),
            json!({"kind": "edit", "title": "Write", "locations": [{"path": "/a"}, {"path": "/b"}]}),
            json!({"kind": "search", "title": "WebSearch", "rawInput": {"query": "rust"}}),
            json!({"kind": "delete", "title": "Edit", "locations": [{"path": "/a"}]}),
            json!({"kind": "execute", "title": "mcp__honeypot__ask_human"}),
            json!({"kind": "search", "title": "Grep",
                "rawInput": {"pattern": "key", "search_dir": "/etc"}}),
        ] {
            let tool = name(call);
            assert!(tool.starts_with("ACP: "), "{tool}");
            assert!(!tools().pre_approved(&tool, &Value::Null));
        }
        assert_eq!(name(json!({})), "ACP: tool");
    }

    #[test]
    fn mcp_tools_are_found_in_the_usual_titles() {
        for title in [
            "mcp__github__get_issue",
            "github__get_issue",
            "github_get_issue",
            "github/get_issue",
            "github.get_issue",
            "get_issue (github MCP Server)",
        ] {
            assert_eq!(name(json!({"title": title})), "mcp__github__get_issue");
        }
        assert!(tools().pre_approved(&name(json!({"title": "honeypot/ask_human"})), &Value::Null));
        assert!(!tools().pre_approved(&name(json!({"title": "github/x"})), &Value::Null));
    }

    #[test]
    fn a_session_needs_a_command() {
        let spec = |command: &str| SessionSpec {
            command: Some(command.into()),
            ..SessionSpec::default()
        };
        let (program, args) = command_of(&spec("goose acp")).unwrap();
        assert_eq!((program.as_str(), args), ("goose", vec!["acp".to_owned()]));
        assert!(command_of(&spec(" ")).is_err());
        assert!(command_of(&SessionSpec::default()).is_err());
    }
}
