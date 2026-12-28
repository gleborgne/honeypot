//! The commands Claude Code offers in a conversation: its own, those of the person, of the
//! project and of the plugins, and the skills.

use honeypot_core::SlashCommand;
use honeypot_process::SpawnSpec;
use serde_json::json;

use super::{ClaudeConfig, ClaudeHarness, artifacts, install_session_skills};
use crate::commands::{Question, read_list, within_time};
use crate::models::Talk;
use crate::{HarnessError, SessionSpec};

pub(super) async fn list(
    config: &ClaudeConfig,
    spec: SessionSpec,
) -> Result<Vec<SlashCommand>, HarnessError> {
    let question = Question::new(spec);
    install_session_skills(&question.spec)?;
    let spawn = SpawnSpec::new(&config.binary)
        .args(ClaudeHarness::build_args(config, &question.spec, None))
        // Nothing runs for a list: no MCP server, no hook, no saved session.
        .args([
            "--strict-mcp-config",
            "--no-session-persistence",
            "--settings",
            r#"{"disableAllHooks":true}"#,
        ])
        .cwd(&question.spec.workdir);
    // `/design` is in the list only when the session has artifacts.
    let mut spawn = artifacts::turn_on(spawn, &question.spec);
    for (name, value) in &question.spec.env {
        spawn = spawn.env(name, value);
    }
    let failed = |e: crate::models::ListError| HarnessError::Spawn(e.to_string());
    within_time(async {
        let mut talk = Talk::start(&spawn).map_err(failed)?;
        talk.send(json!({"type": "control_request", "request_id": "commands",
            "request": {"subtype": "initialize"}}))
            .await
            .map_err(failed)?;
        let answer = talk
            .wait(|m| m["type"] == "control_response")
            .await
            .map_err(failed)?;
        let answer = &answer["response"];
        if answer["subtype"] == "error" {
            return Err(HarnessError::Spawn(answer["error"].to_string()));
        }
        Ok(read_list(&answer["response"]["commands"], |c| {
            c["argumentHint"].as_str()
        }))
    })
    .await
}
