//! Artifacts: the pages Claude Code publishes on claude.ai, and `/design` that makes one.
//!
//! With `-p`, Claude Code leaves them out, `/design` included, unless `CLAUDE_CODE_ARTIFACT=1`
//! is set. The public documentation does not name this variable: only the texts of the program
//! do (seen in 2.1.358). Without it, or on an account that has no artifact, nothing else changes.
//!
//! A page leaves the machine, and Claude Code may publish a new one without asking. So its
//! tools get an `ask` rule, which wins over any `allow` rule: the call goes through
//! `--permission-prompt-tool`, and the policy of the engine decides (unknown tool: ask).

use honeypot_process::SpawnSpec;

use crate::SessionSpec;

const SWITCH: &str = "CLAUDE_CODE_ARTIFACT";

/// The built-in tools (`Artifact`, `ArtifactData`…), and the server that replaces them in some
/// sessions. A name with a `*` gives no warning in a version that has no such tool.
const ASK_FIRST: &str = r#"{"permissions":{"ask":["Artifact*","mcp__claude-artifacts__*"]}}"#;

/// Turns artifacts on, except for a session that only reads. To be called before the variables
/// of the session are added: they win, and so does the value the person gave to the switch.
pub(super) fn turn_on(spawn: SpawnSpec, spec: &SessionSpec) -> SpawnSpec {
    if spec.read_only || std::env::var_os(SWITCH).is_some() {
        return spawn;
    }
    spawn.env(SWITCH, "1")
}

/// Every call of an artifact tool asks. Also when HoneyPot did not turn artifacts on: the
/// person may have done it for the whole machine.
pub(super) fn ask_first(spawn: SpawnSpec) -> SpawnSpec {
    spawn.args(["--settings", ASK_FIRST])
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn switched_on(spec: &SessionSpec) -> bool {
        turn_on(SpawnSpec::new("claude"), spec)
            .env
            .contains(&(SWITCH.into(), "1".into()))
    }

    #[test]
    fn a_session_that_only_reads_publishes_nothing() {
        // The machine that runs the tests may have its own value: nothing is added then.
        let free = std::env::var_os(SWITCH).is_none();
        assert_eq!(switched_on(&SessionSpec::default()), free);
        assert!(!switched_on(&SessionSpec {
            read_only: true,
            ..SessionSpec::default()
        }));
    }

    #[test]
    fn publishing_always_asks() {
        let args = ask_first(SpawnSpec::new("claude")).args;
        assert_eq!(args[0], "--settings");
        let settings: Value = serde_json::from_str(args[1].to_str().unwrap()).unwrap();
        assert_eq!(
            settings["permissions"],
            json!({"ask": ["Artifact*", "mcp__claude-artifacts__*"]})
        );
    }
}
