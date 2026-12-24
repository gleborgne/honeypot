//! OpenCode connector: `opencode acp`, over [`crate::acp`]. Checked against OpenCode 1.19.6.
//!
//! # Settings
//!
//! OpenCode merges `OPENCODE_CONFIG_CONTENT` on top of the settings of the person and of the
//! project ([`config`]). HoneyPot gives there an agent of its own, `honeypot-agent`, so that
//! nothing is written in the repository or the home folder, and the login stays.
//!
//! # Permissions
//!
//! OpenCode runs most tools without asking. The rules of `honeypot-agent` come after all the
//! others: every tool asks, and the policy of HoneyPot answers. Three tools do not ask, as they
//! touch nothing: `skill`, `todowrite`, and `external_directory` (a second question about a call
//! that already asks). Two are removed: `task` starts another agent, whose questions never come
//! over ACP, and `question` opens a dialog ACP does not carry.
//!
//! # Names of the tools
//!
//! The first title of a call is the name of its tool; the next ones are sentences. The input is
//! only complete once the call runs or asks ([`AcpOptions::late_input`]).
//!
//! # Agent options
//!
//! | Option | OpenCode | How |
//! |---|---|---|
//! | `mcp_servers` | yes | ACP `mcpServers` |
//! | `skills` | yes | copied in the session folder, `skills.paths` |
//! | `tools.allow` / `tools.deny` | yes | `permission`: `deny` removes a tool. `edit`, `write` and `apply_patch` are one permission: they go together |
//! | `user_settings: false` | no | the login is with them |
//!
//! The system prompt is a file of `instructions`. The model is named `provider/model`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use honeypot_core::capabilities::{OPENCODE_TOOLS, hides_honeypot_tools, opencode_tool};
use honeypot_core::{HarnessKind, SessionControls, SlashCommand, ToolSelection};
use serde_json::{Map, Value, json};

use crate::acp::tool_names::{is_honeypot_tool, mcp_tool, server_names};
use crate::acp::{self, AcpOptions, ResumeMethod, ToolTranslator};
use crate::commands::Question;
use crate::{
    Harness, HarnessError, HarnessSession, OwnMeans, SessionSpec, install_skills, instructions,
};

const AGENT_NAME: &str = "honeypot-agent";

/// Harness that launches `opencode acp`.
#[derive(Debug, Clone)]
pub struct OpencodeHarness {
    program: String,
    args: Vec<String>,
}

impl Default for OpencodeHarness {
    fn default() -> Self {
        Self::new()
    }
}

impl OpencodeHarness {
    /// Uses `opencode` from the `PATH`.
    pub fn new() -> Self {
        Self::with_command("opencode", vec!["acp".into()])
    }

    /// Custom launch command; `args` must start its ACP server.
    pub fn with_command(program: impl Into<String>, args: Vec<String>) -> Self {
        Self {
            program: program.into(),
            args,
        }
    }
}

/// The permission that decides for a tool.
fn permission_of(tool: &str) -> String {
    if let Some(rest) = tool.strip_prefix("mcp__") {
        return match rest.split_once("__") {
            Some((server, tool)) => format!("{server}_{tool}"),
            None => format!("{}_*", rest.trim_end_matches('*').trim_end_matches('_')),
        };
    }
    match opencode_tool(tool) {
        "write" | "apply_patch" => "edit".to_owned(),
        other => other.to_owned(),
    }
}

/// The rules of the agent. The last one that matches wins: the wildcards go first, which the
/// alphabetical order of a [`Map`] does for `*`.
fn permissions(selection: &ToolSelection, servers: &[String]) -> Value {
    let mut rules = Map::new();
    let mut set = |tool: String, action: &str| rules.insert(tool, json!(action));
    match &selection.allow {
        None => {
            set("*".into(), "ask");
            for tool in OPENCODE_TOOLS {
                set(tool.into(), "ask");
            }
        }
        Some(allowed) => {
            set("*".into(), "deny");
            for tool in OPENCODE_TOOLS {
                set(tool.into(), "deny");
            }
            for server in servers {
                set(format!("{server}_*"), "ask");
            }
            for tool in allowed.iter().filter(|tool| !tool.contains('(')) {
                set(permission_of(tool), "ask");
            }
        }
    }
    for tool in ["external_directory", "skill", "todowrite"] {
        set(tool.into(), "allow");
    }
    for tool in selection.denied() {
        if hides_honeypot_tools(tool) || tool.contains('(') {
            tracing::warn!(%tool, "OpenCode cannot remove this from an agent: ignored");
        } else {
            set(permission_of(tool), "deny");
        }
    }
    for tool in ["task", "question"] {
        set(tool.into(), "deny");
    }
    Value::Object(rules)
}

/// The shell OpenCode is told to use on Windows, where its own choice depends on what is
/// installed: the policy must know how a line is read.
///
/// PowerShell 7 from the Microsoft Store is a link of a special kind that OpenCode cannot read:
/// every prompt then fails. Windows' own PowerShell takes its place.
fn windows_shell(pwsh: Option<PathBuf>) -> String {
    let readable = |path: &PathBuf| {
        let mut parts = path.components();
        !parts.any(|part| part.as_os_str().eq_ignore_ascii_case("WindowsApps"))
    };
    pwsh.filter(readable).map_or_else(
        || "powershell".to_owned(),
        |path| path.to_string_lossy().into_owned(),
    )
}

/// The policy's name of that shell.
const SHELL_TOOL: &str = if cfg!(windows) { "PowerShell" } else { "Bash" };

/// The settings of a session.
fn config(spec: &SessionSpec, instructions: Option<&Path>, skills: Option<&Path>) -> Value {
    let rules = permissions(&spec.tools, &server_names(spec));
    let mut config = json!({
        "default_agent": AGENT_NAME,
        "permission": rules,
        "agent": {AGENT_NAME: {
            "mode": "primary",
            "description": "HoneyPot worker agent.",
            "permission": rules,
        }},
    });
    if let Some(file) = instructions {
        config["instructions"] = json!([file]);
    }
    if let Some(folder) = skills {
        config["skills"] = json!({"paths": [folder]});
    }
    if cfg!(windows) {
        config["shell"] = json!(windows_shell(honeypot_process::find_program("pwsh")));
    }
    config
}

/// Writes the files of the session and returns the spec of the ACP session.
fn prepare(spec: &SessionSpec) -> Result<SessionSpec, HarnessError> {
    let folder = instructions::session_folder(spec, "OpenCode")?;
    let file = instructions::write(spec, folder)?;
    let skills = folder.join("skills");
    install_skills(&spec.skills, &skills)?;
    let skills = (!spec.skills.is_empty()).then_some(skills.as_path());
    let config = config(spec, file.as_deref(), skills);

    let mut session = spec.clone();
    session
        .env
        .insert("OPENCODE_CONFIG_CONTENT".into(), config.to_string());
    // Carried by the file, not by the first prompt.
    session.system_prompt = None;
    Ok(session)
}

fn options(spec: &SessionSpec) -> AcpOptions {
    AcpOptions {
        resume: ResumeMethod::Declared,
        tools: Some(Arc::new(OpencodeTools {
            servers: server_names(spec),
        })),
        model: spec.model.clone(),
        effort: spec.effort.clone(),
        late_input: true,
        needs_http_mcp: true,
        ..AcpOptions::default()
    }
}

#[async_trait]
impl Harness for OpencodeHarness {
    fn kind(&self) -> HarnessKind {
        HarnessKind::Opencode
    }

    fn own_means(&self, _tools: &ToolSelection) -> OwnMeans {
        // Nothing says that it gives a plan.
        OwnMeans {
            plan: false,
            permissions: true,
        }
    }

    fn controls(&self) -> SessionControls {
        acp::CONTROLS
    }

    async fn start(&self, spec: SessionSpec) -> Result<Box<dyn HarnessSession>, HarnessError> {
        let spec = prepare(&spec)?;
        let session = acp::launch(&self.program, &self.args, &spec, options(&spec)).await?;
        Ok(Box::new(session))
    }

    async fn commands(&self, spec: SessionSpec) -> Result<Vec<SlashCommand>, HarnessError> {
        let question = Question::new(spec);
        let spec = prepare(&question.spec)?;
        acp::commands::list(&self.program, &self.args, &spec, options(&spec)).await
    }
}

/// Reads the tool calls of OpenCode.
#[derive(Debug)]
struct OpencodeTools {
    servers: Vec<String>,
}

/// Renames a field, when it is there.
fn rename(input: &mut Value, from: &str, to: &str) {
    if let Some(fields) = input.as_object_mut()
        && let Some(value) = fields.remove(from)
    {
        fields.insert(to.to_owned(), value);
    }
}

/// The only file a patch touches. `None` when it touches several or deletes one: the policy
/// judges one path, and a deletion is not an edit.
fn patched_file(input: &Value) -> Option<&str> {
    let mut files = Vec::new();
    for line in input["patchText"].as_str()?.lines() {
        let Some(line) = line.trim().strip_prefix("*** ") else {
            continue;
        };
        if line.starts_with("Delete File:") {
            return None;
        }
        let file = ["Add File:", "Update File:", "Move to:"]
            .iter()
            .find_map(|mark| line.strip_prefix(mark));
        files.extend(file.map(str::trim));
    }
    files.dedup();
    match files[..] {
        [file] => Some(file),
        _ => None,
    }
}

impl ToolTranslator for OpencodeTools {
    fn translate(&self, call: &Value) -> (String, Value) {
        let title = call["title"].as_str().unwrap_or("tool");
        let mut input = call["rawInput"].clone();
        let tool = match title {
            "bash" => SHELL_TOOL,
            "grep" => "Grep",
            "glob" => "Glob",
            "list" => "LS",
            "webfetch" => "WebFetch",
            "websearch" => "WebSearch",
            "read" | "write" | "edit" => {
                rename(&mut input, "filePath", "file_path");
                // What the permission request says of the file.
                rename(&mut input, "filepath", "file_path");
                rename(&mut input, "oldString", "old_string");
                rename(&mut input, "newString", "new_string");
                match title {
                    "read" => "Read",
                    "write" => "Write",
                    _ => "Edit",
                }
            }
            "apply_patch" => {
                let Some(file) = patched_file(&input).map(str::to_owned) else {
                    return (title.to_owned(), input);
                };
                input["file_path"] = json!(file);
                "Edit"
            }
            other => {
                let tool = mcp_tool(other, &self.servers, &["_"]).unwrap_or_else(|| {
                    // Not a name of the policy, whatever the person called their own tools.
                    let ours = other.starts_with("mcp__")
                        || other.contains(|c: char| c.is_ascii_uppercase());
                    if ours {
                        format!("OpenCode: {other}")
                    } else {
                        other.to_owned()
                    }
                });
                return (tool, input);
            }
        };
        (tool.to_owned(), input)
    }

    fn pre_approved(&self, tool: &str, _input: &Value) -> bool {
        is_honeypot_tool(tool)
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

    #[cfg(windows)]
    #[test]
    fn the_powershell_of_the_store_is_left_aside() {
        let store = r"C:\Users\a\AppData\Local\Microsoft\WindowsApps\pwsh.exe";
        assert_eq!(windows_shell(Some(store.into())), "powershell");
        assert_eq!(windows_shell(None), "powershell");
        let installed = r"C:\Program Files\PowerShell\7\pwsh.exe";
        assert_eq!(windows_shell(Some(installed.into())), installed);
    }

    #[test]
    fn every_tool_asks_and_no_other_agent_starts() {
        let rules = permissions(&ToolSelection::default(), &["honeypot".into()]);
        for tool in ["*", "bash", "edit", "read", "webfetch"] {
            assert_eq!(rules[tool], "ask", "{tool}");
        }
        assert_eq!(
            (&rules["task"], &rules["question"]),
            (&json!("deny"), &json!("deny"))
        );
        // The wildcard is the first rule.
        assert_eq!(rules.as_object().unwrap().keys().next().unwrap(), "*");
    }

    #[test]
    fn a_selection_keeps_the_tools_of_the_servers() {
        let servers = ["github".to_owned(), "honeypot".to_owned()];
        let rules = permissions(
            &selection(
                Some(&["Read", "Write", "task"]),
                &["mcp__github__drop", "mcp__honeypot__x"],
            ),
            &servers,
        );
        assert_eq!(rules["*"], "deny");
        assert_eq!(
            (&rules["read"], &rules["edit"]),
            (&json!("ask"), &json!("ask"))
        );
        assert_eq!(
            (&rules["bash"], &rules["task"]),
            (&json!("deny"), &json!("deny"))
        );
        assert_eq!(rules["honeypot_*"], "ask");
        assert_eq!(rules["github_drop"], "deny");
        assert_eq!(rules["honeypot_x"], Value::Null);
        let rules = permissions(&selection(None, &["Bash", "mcp__github", "*"]), &servers);
        assert_eq!(
            (&rules["bash"], &rules["github_*"]),
            (&json!("deny"), &json!("deny"))
        );
        assert_eq!(rules["*"], "ask");
    }

    #[test]
    fn the_session_folder_holds_the_files() {
        let tmp = tempfile::tempdir().unwrap();
        let skill = tmp.path().join("greet");
        std::fs::create_dir_all(&skill).unwrap();
        std::fs::write(skill.join("SKILL.md"), "hi").unwrap();
        let session = tmp.path().join("session");
        let spec = SessionSpec {
            session_dir: Some(session.clone()),
            system_prompt: Some("Be brief.".into()),
            skills: vec![crate::SkillSource {
                name: "greet".into(),
                dir: skill,
            }],
            ..SessionSpec::default()
        };
        let prepared = prepare(&spec).unwrap();
        assert_eq!(prepared.system_prompt, None);
        let config: Value = serde_json::from_str(&prepared.env["OPENCODE_CONFIG_CONTENT"]).unwrap();
        assert_eq!(config["default_agent"], AGENT_NAME);
        assert_eq!(
            config["agent"][AGENT_NAME]["permission"],
            config["permission"]
        );
        assert_eq!(config["skills"]["paths"], json!([session.join("skills")]));
        assert!(session.join("skills/greet/SKILL.md").exists());
        assert!(config["instructions"][0].is_string());
        assert!(prepare(&SessionSpec::default()).is_err());
    }

    #[test]
    fn calls_get_the_names_of_the_policy() {
        let tools = OpencodeTools {
            servers: vec!["honeypot".into()],
        };
        let call = |title: &str, input: Value| {
            tools.translate(&json!({"title": title, "rawInput": input}))
        };
        assert_eq!(call("bash", json!({"command": "ls"})).0, SHELL_TOOL);
        assert_eq!(
            call("read", json!({"filePath": "a"})),
            ("Read".into(), json!({"file_path": "a"}))
        );
        // The permission request names the file its own way: it is the one that counts.
        assert_eq!(
            call(
                "edit",
                json!({"filePath": "a", "filepath": "/w/a", "oldString": "x"})
            ),
            (
                "Edit".into(),
                json!({"file_path": "/w/a", "old_string": "x"})
            )
        );
        let ours = call("honeypot_ask_human", json!({})).0;
        assert!(tools.pre_approved(&ours, &Value::Null));
        for title in ["Read", "mcp__honeypots__x", "Fetch a page"] {
            assert_eq!(call(title, json!({})).0, format!("OpenCode: {title}"));
        }
        assert_eq!(call("todowrite", json!({})).0, "todowrite");
    }

    #[test]
    fn a_patch_is_an_edit_of_its_only_file() {
        let tools = OpencodeTools { servers: vec![] };
        let patch = |text: &str| {
            tools.translate(&json!({"title": "apply_patch", "rawInput": {"patchText": text}}))
        };
        let (tool, input) =
            patch("*** Begin Patch\n*** Update File: src/a.rs\n@@\n-x\n+y\n*** End Patch");
        assert_eq!(
            (tool.as_str(), &input["file_path"]),
            ("Edit", &json!("src/a.rs"))
        );
        for text in [
            "*** Update File: a\n*** Update File: b",
            "*** Update File: a\n*** Move to: ../b",
            "*** Update File: a\n*** Delete File: a",
            "nothing",
        ] {
            assert_eq!(patch(text).0, "apply_patch", "{text}");
        }
    }
}
