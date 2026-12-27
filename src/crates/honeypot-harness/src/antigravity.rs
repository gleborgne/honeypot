//! Antigravity connector: an ACP client that launches `agy acp --process-per-session`
//! (`docs/ARCHITECTURE-TASKS.md` §9). Everything protocol-related lives in [`crate::acp`].
//!
//! # Session layout
//!
//! `agy` has its own sub-agents, which only a custom agent definition with an explicit
//! `tools` list removes. It reads that definition from `.agents/agents/` in the session's
//! working folder, so the session runs in [`SessionSpec::session_dir`] (data folder) and
//! nothing is ever added to the user's repository:
//!
//! - `<session_dir>/.agents/agents/honeypot-agent.md`: written at every start and resume,
//!   selected with `--agent`. Its body names the real working directory and carries the
//!   system prompt.
//! - process and ACP `cwd` = `session_dir`;
//! - ACP `additionalDirectories` = the agent's `workdir`, then its `additional_dirs`.
//!
//! MCP servers go through the ACP `mcpServers` parameter; HoneyPot's own is also listed in
//! `_meta.antigravity.eagerMcpServers`. Resume uses `session/resume`.
//!
//! A turn that fails (unknown tool in the definition, for instance) still ends with
//! `end_turn` and reports nothing over ACP: a turn with no message and no tool call is
//! therefore an error.
//!
//! # Permissions
//!
//! `agy` only asks when the user's own settings say so: with `toolPermission:
//! always-proceed` it would run everything without HoneyPot knowing. A `PreToolUse` hook of
//! the session folder answers `force_ask` for every tool, which brings back
//! `session/request_permission` whatever the settings are, and leaves them untouched:
//!
//! - `<session_dir>/.agents/hooks.json` prints `<session_dir>/.agents/honeypot-ask.json`
//!   (hooks run from their own folder).
//!
//! `agy` treats a hook that fails as "no opinion", hence a command that only prints a file.
//! [`AgyTools`] gives the requests the names of the permission policy, and approves
//! HoneyPot's own tools as the Claude connector does.
//!
//! # Pictures
//!
//! `generate_image` ends without a word on what it made (seen with `agy` 1.6.3). The picture is
//! in the folder of the conversation, which bears the id of the ACP session:
//! `~/.gemini/antigravity-cli/brain/<session>/<ImageName>_<epoch ms>.jpg`.
//!
//! # Agent options
//!
//! | Option | Antigravity | How |
//! |---|---|---|
//! | `mcp_servers` | yes | ACP `mcpServers`, as for Codex |
//! | `tools.allow` / `tools.deny` | yes | the definition's `tools` list ([`ANTIGRAVITY_TOOLS`]) |
//! | `skills`, `user_settings: false` | no | ignored (`honeypot validate` warns) |
//!
//! `spec.model` and `spec.effort` are set with `session/set_config_option` (`model`,
//! `thought_level`): `agy acp` has no flag for them. The change is limited to the session.
//! A model is named by its id (`gemini-4-neon`); an unknown one fails the start.

mod limits;

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use honeypot_core::capabilities::{ANTIGRAVITY_TOOLS, antigravity_tool, hides_honeypot_tools};
use honeypot_core::{HONEYPOT_MCP_SERVER, HarnessKind, LimitReport, SessionControls, SlashCommand};
use serde_json::{Value, json};

use crate::acp::{self, AcpOptions, ResumeMethod, ToolTranslator};
use crate::commands::Question;
use crate::{Harness, HarnessError, HarnessSession, OwnMeans, SessionSpec, ToolSelection};

/// Name of the agent definition HoneyPot writes and selects.
pub const AGENT_NAME: &str = "honeypot-agent";

const EMPTY_TURN_ERROR: &str = "Antigravity ended the turn without any message or tool call: \
    the turn failed (see the logs in ~/.gemini/antigravity-cli/log)";

/// File holding the answer of the `PreToolUse` hook.
const ASK_FILE: &str = "honeypot-ask.json";

/// Harness that launches `agy` and talks ACP to it.
#[derive(Debug, Clone)]
pub struct AntigravityHarness {
    program: String,
    base_args: Vec<String>,
}

impl Default for AntigravityHarness {
    fn default() -> Self {
        Self::new()
    }
}

impl AntigravityHarness {
    /// Uses `agy` from the `PATH`.
    pub fn new() -> Self {
        Self::with_command("agy", Vec::new())
    }

    /// Custom launch command; `args` come before the `acp` sub-command.
    pub fn with_command(program: impl Into<String>, args: Vec<String>) -> Self {
        Self {
            program: program.into(),
            base_args: args,
        }
    }

    fn args(&self) -> Vec<String> {
        let mut args = self.base_args.clone();
        args.extend(["acp", "--process-per-session", "--agent", AGENT_NAME].map(String::from));
        args
    }
}

/// The `tools` list of the agent definition. Only names of [`ANTIGRAVITY_TOOLS`] ever come
/// out; an unknown name in `tools.allow` is an error, since `agy` would fail every turn.
fn tool_list(selection: &ToolSelection) -> Result<Vec<&'static str>, HarnessError> {
    // MCP entries are not built-in tools: MCP servers are inherited as a whole.
    let allowed = match &selection.allow {
        None => ANTIGRAVITY_TOOLS.to_vec(),
        Some(names) => names
            .iter()
            .filter(|name| !name.starts_with("mcp__"))
            .map(|name| {
                antigravity_tool(name).ok_or_else(|| {
                    HarnessError::Unsupported(format!(
                        "unknown Antigravity tool `{name}` in tools.allow (known: {})",
                        ANTIGRAVITY_TOOLS.join(", ")
                    ))
                })
            })
            .collect::<Result<Vec<_>, _>>()?,
    };
    // A denied tool Antigravity does not have is not available anyway.
    let denied: Vec<&str> = selection
        .denied()
        .iter()
        .filter(|entry| !hides_honeypot_tools(entry))
        .filter_map(|entry| antigravity_tool(entry))
        .collect();
    let tools: Vec<&'static str> = ANTIGRAVITY_TOOLS
        .into_iter()
        .filter(|tool| allowed.contains(tool) && !denied.contains(tool))
        .collect();
    if tools.is_empty() {
        // Not tried with the real tool: an empty list could mean "the default tools".
        return Err(HarnessError::Unsupported(
            "Antigravity needs at least one built-in tool".into(),
        ));
    }
    Ok(tools)
}

/// The Markdown of the agent definition.
fn definition(
    tools: &[&str],
    workdir: &Path,
    others: &[PathBuf],
    system_prompt: Option<&str>,
) -> String {
    let mut out = format!(
        "---\nname: {AGENT_NAME}\ndescription: HoneyPot worker agent.\nmainAgent: true\n\
         subagent: false\ntools:\n"
    );
    for tool in tools {
        out.push_str(&format!("  - {tool}\n"));
    }
    out.push_str("inheritMcp: true\n---\n\nYou are a worker agent of HoneyPot.\n");
    out.push_str(&format!(
        "\n## Working directory\n\nYour working directory is `{}`. The current directory of \
         the session is not it: it is a private HoneyPot folder, where you must not create or \
         change any file. Use absolute paths under your working directory for every file \
         operation, and run every command from your working directory.\n",
        workdir.display()
    ));
    if !others.is_empty() {
        out.push_str("\nYou also have access to these directories:\n\n");
        for dir in others {
            out.push_str(&format!("- `{}`\n", dir.display()));
        }
    }
    if let Some(prompt) = system_prompt.map(str::trim).filter(|p| !p.is_empty()) {
        out.push_str(&format!("\n## Instructions\n\n{prompt}\n"));
    }
    out
}

/// Writes the hook that makes `agy` ask before every tool call (see the module docs).
fn write_hooks(folder: &Path) -> Result<(), HarnessError> {
    let print = if cfg!(windows) { "type" } else { "cat" };
    let hooks = json!({"honeypot": {"PreToolUse": [{
        "matcher": "*",
        "hooks": [{"type": "command", "command": format!("{print} {ASK_FILE}"), "timeout": 10}],
    }]}});
    let answer = json!({"decision": "force_ask", "reason": "HoneyPot decides."});
    std::fs::write(folder.join(ASK_FILE), answer.to_string())?;
    std::fs::write(folder.join("hooks.json"), hooks.to_string())?;
    Ok(())
}

/// The policy's name for the shell `run_command` uses: it decides how a line is split.
const SHELL_TOOL: &str = if cfg!(windows) { "PowerShell" } else { "Bash" };

/// Extensions of the pictures `agy` may write.
const PICTURES: [&str; 4] = ["jpg", "jpeg", "png", "webp"];

/// Reads the tool calls of `agy`: `name` is the tool, `rawInput` its arguments.
#[derive(Debug)]
struct AgyTools {
    /// Names of the session's MCP servers, longest first: `mcp_a_b_c` is tool `c` of `a_b`
    /// before being tool `b_c` of `a`.
    servers: Vec<String>,
    /// Where `agy` keeps its own files: the instructions of HoneyPot's MCP server, which it
    /// reads before using the tools, and the pictures it draws.
    home: Option<PathBuf>,
}

impl AgyTools {
    fn new(mut servers: Vec<String>) -> Self {
        servers.sort_by_key(|name| std::cmp::Reverse(name.len()));
        let home = std::env::home_dir().map(|home| home.join(".gemini/antigravity-cli"));
        Self { servers, home }
    }

    fn mcp_name(&self, name: &str) -> Option<String> {
        let rest = name.strip_prefix("mcp_")?;
        self.servers.iter().find_map(|server| {
            let tool = rest.strip_prefix(server.as_str())?.strip_prefix('_')?;
            (!tool.is_empty()).then(|| format!("mcp__{server}__{tool}"))
        })
    }

    /// Whether the call reads a file below a `folder` of the home of `agy`.
    fn reads_below(
        &self,
        tool: &str,
        input: &Value,
        folder: impl FnOnce(&Path) -> PathBuf,
    ) -> bool {
        let path = input.get("file_path").and_then(Value::as_str);
        match (tool, path.map(Path::new), &self.home) {
            ("Read", Some(path), Some(home)) => {
                path.starts_with(folder(home))
                    && !path.components().any(|c| c == Component::ParentDir)
            }
            _ => false,
        }
    }
}

/// The id of a session that can name a folder, and nothing else.
fn is_plain_id(session: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    !session.is_empty() && session.chars().all(plain)
}

impl ToolTranslator for AgyTools {
    fn translate(&self, tool_call: &Value) -> (String, Value) {
        let name = ["name", "title", "kind"]
            .iter()
            .find_map(|key| tool_call.get(key).and_then(Value::as_str))
            .unwrap_or("tool");
        let mut input = ["rawInput", "args"]
            .iter()
            .find_map(|key| tool_call.get(key).filter(|v| !v.is_null()))
            .cloned()
            .unwrap_or(Value::Null);
        let (tool, from, to) = match name {
            "run_command" => (SHELL_TOOL, "CommandLine", "command"),
            "read_file" => ("Read", "Path", "file_path"),
            "write_file" => ("Write", "Path", "file_path"),
            "edit_file" => ("Edit", "Path", "file_path"),
            other => {
                let tool = self.mcp_name(other).unwrap_or_else(|| other.to_owned());
                return (tool, input);
            }
        };
        // Renamed, not copied. Without the expected field the policy asks the human.
        if let Some(fields) = input.as_object_mut()
            && let Some(value) = fields.remove(from)
        {
            fields.insert(to.to_owned(), value);
        }
        (tool.to_owned(), input)
    }

    fn pre_approved(&self, tool: &str, input: &Value) -> bool {
        if let Some(rest) = tool.strip_prefix("mcp__") {
            return rest
                .strip_prefix(HONEYPOT_MCP_SERVER)
                .is_some_and(|rest| rest.starts_with("__"));
        }
        self.reads_below(tool, input, |home| {
            home.join("mcp").join(HONEYPOT_MCP_SERVER)
        })
    }

    /// `agy` writes a long result of a tool in a file of the conversation, and reads it there.
    /// The folders of the other conversations stay closed: they may be private.
    fn reads_own_output(&self, session: &str, tool: &str, input: &Value) -> bool {
        is_plain_id(session)
            && self.reads_below(tool, input, |home| {
                home.join("brain").join(session).join(".system_generated")
            })
    }

    fn drawn(
        &self,
        session: &str,
        tool: &str,
        input: &Value,
        since: SystemTime,
    ) -> Option<PathBuf> {
        if tool != "generate_image" || !is_plain_id(session) {
            return None;
        }
        let folder = self.home.as_ref()?.join("brain").join(session);
        let name = input.get("ImageName").and_then(Value::as_str);
        // Several calls may draw at the same time: the name tells which one made a file.
        let named = |file: &Path| {
            let stem = file.file_stem().and_then(|s| s.to_str());
            stem.and_then(|s| s.rsplit_once('_'))
                .is_some_and(|(made, _)| Some(made) == name)
        };
        // A file system may round the time of a file down.
        let since = since - Duration::from_secs(2);
        std::fs::read_dir(folder)
            .ok()?
            .flatten()
            .filter_map(|entry| {
                let made = entry.metadata().ok().filter(|m| m.is_file())?;
                let made = made.modified().ok().filter(|at| *at >= since)?;
                Some((entry.path(), made))
            })
            .filter(|(file, _)| {
                file.extension()
                    .is_some_and(|e| PICTURES.iter().any(|p| e == *p))
            })
            .max_by_key(|(file, made)| (named(file), *made))
            .map(|(file, _)| file)
    }
}

/// Writes the agent definition and the hook into the session folder and returns the spec of the ACP
/// session, which runs there.
fn prepare(spec: &SessionSpec) -> Result<SessionSpec, HarnessError> {
    let session_dir = spec
        .session_dir
        .as_deref()
        .filter(|d| d.is_absolute())
        .ok_or_else(|| {
            HarnessError::Spawn("Antigravity needs an absolute session directory".into())
        })?;
    if !spec.workdir.is_absolute() {
        return Err(HarnessError::Spawn(
            "Antigravity needs an absolute working directory".into(),
        ));
    }
    let tools = tool_list(&spec.tools)?;
    let mut dirs: Vec<PathBuf> = Vec::new();
    for dir in std::iter::once(&spec.workdir).chain(&spec.additional_dirs) {
        if dir != session_dir && !dirs.contains(dir) {
            dirs.push(dir.clone());
        }
    }
    let others: Vec<PathBuf> = dirs
        .iter()
        .filter(|d| **d != spec.workdir)
        .cloned()
        .collect();
    let folder = session_dir.join(".agents").join("agents");
    std::fs::create_dir_all(&folder)?;
    std::fs::write(
        folder.join(format!("{AGENT_NAME}.md")),
        definition(
            &tools,
            &spec.workdir,
            &others,
            spec.system_prompt.as_deref(),
        ),
    )?;

    write_hooks(&session_dir.join(".agents"))?;

    let mut session = spec.clone();
    session.workdir = session_dir.to_path_buf();
    session.additional_dirs = dirs;
    // Carried by the definition, not by the first prompt.
    session.system_prompt = None;
    Ok(session)
}

fn options(spec: &SessionSpec) -> AcpOptions {
    let servers: Vec<String> = acp::session_mcp_servers(spec)
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s.get("name").and_then(Value::as_str).map(str::to_owned))
        .collect();
    let has_honeypot = servers.iter().any(|name| name == HONEYPOT_MCP_SERVER);
    // `mode` too: a mode that approves by itself could come from the user's settings.
    let mut config = vec![("mode", "default".to_owned())];
    // The model first: the levels on offer depend on it.
    config.extend(spec.model.clone().map(|model| ("model", model)));
    config.extend(spec.effort.as_deref().map(|effort| {
        let level = if effort == "max" { "xhigh" } else { effort };
        ("thought_level", level.to_owned())
    }));
    AcpOptions {
        resume: ResumeMethod::Resume,
        meta: has_honeypot
            .then(|| json!({"antigravity": {"eagerMcpServers": [HONEYPOT_MCP_SERVER]}})),
        empty_turn_error: Some(EMPTY_TURN_ERROR.to_owned()),
        kill_on_stop: true,
        tools: Some(Arc::new(AgyTools::new(servers))),
        config,
        ..AcpOptions::default()
    }
}

#[async_trait]
impl Harness for AntigravityHarness {
    fn kind(&self) -> HarnessKind {
        HarnessKind::Antigravity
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

    async fn commands(&self, spec: SessionSpec) -> Result<Vec<SlashCommand>, HarnessError> {
        let question = Question::new(spec);
        let spec = prepare(&question.spec)?;
        acp::commands::list(&self.program, &self.args(), &spec, options(&spec)).await
    }

    async fn limits(&self, spec: SessionSpec) -> Result<LimitReport, HarnessError> {
        limits::read(&self.program, &self.base_args, &spec).await
    }

    async fn start(&self, spec: SessionSpec) -> Result<Box<dyn HarnessSession>, HarnessError> {
        let spec = prepare(&spec)?;
        let session = acp::launch(&self.program, &self.args(), &spec, options(&spec)).await?;
        Ok(Box::new(session))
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
    fn tool_selection_becomes_the_tools_list() {
        assert_eq!(
            tool_list(&ToolSelection::default()).unwrap(),
            ANTIGRAVITY_TOOLS
        );
        // Claude names are accepted; MCP entries are not built-in tools.
        assert_eq!(
            tool_list(&selection(
                Some(&["Bash", "Read", "mcp__github__x", "generate_image"]),
                &["WebFetch", "*"]
            ))
            .unwrap(),
            ["read_file", "run_command", "generate_image"]
        );
        assert_eq!(
            tool_list(&selection(None, &["Bash", "write_file", "generate_image"])).unwrap(),
            ["read_file", "edit_file"]
        );
        let err = tool_list(&selection(Some(&["create_file"]), &[])).unwrap_err();
        assert!(err.to_string().contains("create_file"), "{err}");
        assert!(tool_list(&selection(Some(&[]), &[])).is_err());
    }

    #[test]
    fn the_session_runs_in_its_own_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let (repo, extra, session) = (
            tmp.path().join("repo"),
            tmp.path().join("extra"),
            tmp.path().join("session"),
        );
        std::fs::create_dir_all(&repo).unwrap();
        let spec = SessionSpec {
            workdir: repo.clone(),
            additional_dirs: vec![extra.clone(), repo.clone()],
            session_dir: Some(session.clone()),
            system_prompt: Some("Be brief.".into()),
            ..SessionSpec::default()
        };
        let prepared = prepare(&spec).unwrap();
        assert_eq!(prepared.workdir, session);
        assert_eq!(prepared.additional_dirs, [repo.clone(), extra.clone()]);
        assert_eq!(prepared.system_prompt, None);
        assert_eq!(std::fs::read_dir(&repo).unwrap().count(), 0);

        let text =
            std::fs::read_to_string(session.join(".agents/agents/honeypot-agent.md")).unwrap();
        let (front, body) = text
            .strip_prefix("---\n")
            .unwrap()
            .split_once("\n---\n")
            .unwrap();
        let front: serde_yaml_ng::Value = serde_yaml_ng::from_str(front).unwrap();
        assert_eq!(front["name"], AGENT_NAME);
        assert_eq!(
            front["tools"],
            serde_yaml_ng::to_value(ANTIGRAVITY_TOOLS).unwrap()
        );
        assert!(body.contains(&format!("working directory is `{}`", repo.display())));
        assert!(body.contains(&format!("- `{}`", extra.display())));
        assert!(body.contains("Be brief."));

        let json_file = |name: &str| -> Value {
            let text = std::fs::read_to_string(session.join(".agents").join(name)).unwrap();
            serde_json::from_str(&text).unwrap()
        };
        assert_eq!(json_file(ASK_FILE)["decision"], "force_ask");
        let hook = &json_file("hooks.json")["honeypot"]["PreToolUse"][0];
        assert_eq!(hook["matcher"], "*");
        assert!(
            hook["hooks"][0]["command"]
                .as_str()
                .unwrap()
                .ends_with(ASK_FILE)
        );
    }

    #[test]
    fn tool_calls_get_the_names_of_the_permission_policy() {
        let tools = AgyTools::new(vec!["a".into(), "a_b".into(), "honeypot".into()]);
        let call = |name: &str, args: Value| {
            tools.translate(&json!({"name": name, "title": "some text", "rawInput": args}))
        };
        assert_eq!(
            call(
                "run_command",
                json!({"CommandLine": "git status", "Cwd": "/x"})
            ),
            (
                SHELL_TOOL.into(),
                json!({"command": "git status", "Cwd": "/x"})
            )
        );
        for (name, tool) in [
            ("read_file", "Read"),
            ("write_file", "Write"),
            ("edit_file", "Edit"),
        ] {
            assert_eq!(
                call(name, json!({"Path": "/x/a.txt"})),
                (tool.into(), json!({"file_path": "/x/a.txt"}))
            );
        }
        assert_eq!(call("mcp_a_b_c", json!({})).0, "mcp__a_b__c");
        assert_eq!(call("mcp_a_x", json!({})).0, "mcp__a__x");
        assert_eq!(call("mcp_other_x", json!({})).0, "mcp_other_x");
        assert_eq!(call("manage_task", json!({})).0, "manage_task");
        assert_eq!(
            tools.translate(&json!({"title": "t"})),
            ("t".into(), Value::Null)
        );
    }

    #[test]
    fn only_honeypot_tools_and_their_instructions_are_pre_approved() {
        let mut tools = AgyTools::new(vec!["honeypot".into(), "honeypot_x".into()]);
        tools.home = Some(std::env::temp_dir());
        let folder = std::env::temp_dir().join("mcp").join("honeypot");
        let name = |raw: &str| tools.translate(&json!({"name": raw})).0;
        assert!(tools.pre_approved(&name("mcp_honeypot_write_artifact"), &Value::Null));
        assert!(!tools.pre_approved(&name("mcp_honeypot_x_erase"), &Value::Null));
        let read = |path: PathBuf| json!({"file_path": path});
        let file = folder.join("instructions.md");
        assert!(tools.pre_approved("Read", &read(file.clone())));
        assert!(!tools.pre_approved("Write", &read(file)));
        assert!(!tools.pre_approved("Read", &read(folder.join("../../settings.json"))));
        assert!(!tools.pre_approved("Read", &read(std::env::temp_dir().join("a"))));
        assert!(!tools.pre_approved("Bash", &json!({"command": "ls"})));
    }

    #[test]
    fn a_session_reads_its_own_long_results_and_no_others() {
        let mut tools = AgyTools::new(Vec::new());
        let home = std::env::temp_dir();
        tools.home = Some(home.clone());
        let output = |session: &str| {
            let steps = home.join("brain").join(session).join(".system_generated");
            json!({"file_path": steps.join("steps/4/output.txt")})
        };
        assert!(tools.reads_own_output("s-1", "Read", &output("s-1")));
        assert!(!tools.reads_own_output("s-1", "Write", &output("s-1")));
        assert!(!tools.reads_own_output("s-1", "Read", &output("s-2")));
        assert!(!tools.reads_own_output("s-1", "Read", &output("s-1/../s-2")));
        assert!(!tools.reads_own_output("", "Read", &output("")));
        let picture = json!({"file_path": home.join("brain/s-1/private.md")});
        assert!(!tools.reads_own_output("s-1", "Read", &picture));
    }

    #[test]
    fn a_drawing_is_found_in_the_folder_of_the_session() {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path().join("brain").join("s-1");
        std::fs::create_dir_all(&folder).unwrap();
        for file in ["red_fox_12.jpg", "cat_13.jpg", "red_fox_14.txt"] {
            std::fs::write(folder.join(file), "x").unwrap();
        }
        let mut tools = AgyTools::new(Vec::new());
        tools.home = Some(home.path().to_path_buf());
        let now = SystemTime::now();
        let fox = json!({"ImageName": "red_fox"});
        let drawn = |session, tool, since| tools.drawn(session, tool, &fox, since);
        assert_eq!(
            drawn("s-1", "generate_image", now),
            Some(folder.join("red_fox_12.jpg"))
        );
        assert_eq!(drawn("s-1", "Read", now), None);
        assert_eq!(drawn("../brain/s-1", "generate_image", now), None);
        // A picture made before the call is not its picture.
        let later = now + Duration::from_secs(60);
        assert_eq!(drawn("s-1", "generate_image", later), None);
    }

    #[test]
    fn session_and_working_directories_are_required() {
        let tmp = tempfile::tempdir().unwrap();
        let no_session = SessionSpec {
            workdir: tmp.path().to_path_buf(),
            ..SessionSpec::default()
        };
        assert!(matches!(prepare(&no_session), Err(HarnessError::Spawn(_))));
        let no_workdir = SessionSpec {
            session_dir: Some(tmp.path().join("s")),
            ..SessionSpec::default()
        };
        assert!(matches!(prepare(&no_workdir), Err(HarnessError::Spawn(_))));
    }

    #[test]
    fn honeypot_server_is_loaded_eagerly() {
        assert_eq!(options(&SessionSpec::default()).meta, None);
        let spec = SessionSpec {
            mcp_config: Some(json!({"mcpServers": [{"type": "http", "name": "honeypot"}]})),
            ..SessionSpec::default()
        };
        assert_eq!(
            options(&spec).meta,
            Some(json!({"antigravity": {"eagerMcpServers": ["honeypot"]}}))
        );
    }
}
