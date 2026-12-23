//! Asking a harness which commands it offers in a conversation.
//!
//! The CLI is started as the conversation starts it (folder, skills, personal settings), says
//! its commands and is stopped: **never** an LLM call, no prompt is sent. Neither HoneyPot's
//! MCP server nor those of the agent are started, so the commands they add are not listed.
//!
//! | Harness | Question |
//! |---|---|
//! | Claude Code | `claude -p`, control request `initialize` |
//! | Codex | `codex app-server`, `skills/list` |
//! | Antigravity | a new ACP session, `available_commands_update` |

use std::path::PathBuf;
use std::time::Duration;

use honeypot_core::SlashCommand;
use serde_json::Value;

use crate::{HarnessError, SessionSpec};

/// Longest wait for the whole answer of a harness.
const TIMEOUT: Duration = Duration::from_secs(30);

/// The settings to ask with, and the folder made for the question.
pub(crate) struct Question {
    pub spec: SessionSpec,
    folder: PathBuf,
}

impl Question {
    /// `spec`, without what only a real session needs. The session folder is another one: a
    /// connector rewrites the files of its session folder, and the real session may run.
    pub fn new(spec: SessionSpec) -> Self {
        let folder =
            std::env::temp_dir().join(format!("honeypot-commands-{}", uuid::Uuid::new_v4()));
        Self {
            spec: SessionSpec {
                session_dir: Some(folder.clone()),
                model: None,
                effort: None,
                system_prompt: None,
                mcp_config: None,
                mcp_servers: Vec::new(),
                resume: None,
                ..spec
            },
            folder,
        }
    }
}

impl Drop for Question {
    fn drop(&mut self) {
        if self.folder.exists()
            && let Err(e) = std::fs::remove_dir_all(&self.folder)
        {
            tracing::debug!(dir = %self.folder.display(), error = %e, "removing a folder");
        }
    }
}

/// `answer`, unless the harness takes too long. Dropping the question stops its process.
pub(crate) async fn within_time(
    answer: impl Future<Output = Result<Vec<SlashCommand>, HarnessError>>,
) -> Result<Vec<SlashCommand>, HarnessError> {
    tokio::time::timeout(TIMEOUT, answer)
        .await
        .map_err(|_| HarnessError::Spawn(format!("no answer after {} s", TIMEOUT.as_secs())))?
}

/// The commands of a JSON list; `hint` reads what goes after the name.
pub(crate) fn read_list<'a>(
    list: &'a Value,
    hint: impl Fn(&'a Value) -> Option<&'a str>,
) -> Vec<SlashCommand> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|command| {
            let name = command["name"].as_str()?.trim().trim_start_matches('/');
            (!name.is_empty()).then(|| SlashCommand {
                name: name.to_owned(),
                description: command["description"]
                    .as_str()
                    .unwrap_or_default()
                    .trim()
                    .to_owned(),
                hint: hint(command)
                    .map(str::trim)
                    .filter(|h| !h.is_empty())
                    .map(str::to_owned),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_list_is_read_without_its_oddities() {
        let list = json!([
            {"name": "/review", "description": " Reviews. ", "hint": "<branch>"},
            {"name": "compact", "hint": ""},
            {"name": " "},
            {"description": "no name"}
        ]);
        let command = |name: &str, description: &str, hint: Option<&str>| SlashCommand {
            name: name.into(),
            description: description.into(),
            hint: hint.map(str::to_owned),
        };
        assert_eq!(
            read_list(&list, |c| c["hint"].as_str()),
            [
                command("review", "Reviews.", Some("<branch>")),
                command("compact", "", None)
            ]
        );
        assert!(read_list(&Value::Null, |_| None).is_empty());
    }

    #[test]
    fn a_question_has_its_own_folder_and_no_secret() {
        let live = PathBuf::from("live");
        let question = Question::new(SessionSpec {
            session_dir: Some(live.clone()),
            resume: Some("s1".into()),
            mcp_config: Some(json!({"mcpServers": {}})),
            ..SessionSpec::default()
        });
        let folder = question.spec.session_dir.clone().unwrap();
        assert_ne!(folder, live);
        assert!(question.spec.resume.is_none() && question.spec.mcp_config.is_none());
        std::fs::create_dir_all(folder.join("skills")).unwrap();
        drop(question);
        assert!(!folder.exists());
    }
}
