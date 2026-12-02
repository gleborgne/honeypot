//! `honeypot task close`: prints the report of a closed task (spec §8).

use honeypot_i18n::t;
use serde_json::Value;

use crate::client::translate_or;
use crate::watch::Style;
use crate::{items, text};

/// Builds the lines to print for a close report (`POST .../tasks/{id}/close`): one line per
/// resource, freed, kept (with the reason) or failed (with the error).
pub fn render(report: &Value, style: Style) -> Vec<String> {
    let task = report.get("task").unwrap_or(&Value::Null);
    let mut lines = vec![t!("cli.task.closed", id = text(task, "id"))];
    let resources = items(report, "resources");
    if resources.is_empty() {
        lines.push(style.dim(&t!("cli.release.nothing")));
    }
    for line in resources {
        let kind = translate_or("cli.release.kind", text(line, "kind"));
        let target = text(line, "target");
        let repo = match text(line, "repo") {
            "" => String::new(),
            repo => format!(" [{repo}]"),
        };
        let rendered = match text(line, "outcome") {
            "freed" => style.green(&t!("cli.release.freed", kind = kind, target = target)),
            "kept" => style.yellow(&t!(
                "cli.release.kept",
                kind = kind,
                target = target,
                reason = translate_or("cli.release.reason", text(line, "reason"))
            )),
            _ => style.red(&t!(
                "cli.release.failed",
                kind = kind,
                target = target,
                error = text(line, "error")
            )),
        };
        lines.push(format!("  {rendered}{}", style.dim(&repo)));
    }
    lines
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn one_line_per_resource_with_targets() {
        let report = json!({
            "task": { "id": "t1" },
            "resources": [
                { "execution": "e1", "repo": "app", "kind": "worktree", "target": "/data/wt/app", "outcome": "freed" },
                { "execution": "e1", "repo": "app", "kind": "branch", "target": "hp/e1", "outcome": "kept", "reason": "unmerged" },
                { "execution": "e1", "kind": "session_dir", "target": "/data/sessions/e1", "outcome": "failed", "error": "busy" },
            ]
        });
        let lines = render(&report, Style::plain());
        assert_eq!(lines.len(), 4);
        assert!(lines[0].contains("t1"));
        assert!(lines[1].contains("/data/wt/app") && lines[1].contains("[app]"));
        assert!(lines[2].contains("hp/e1"));
        assert!(lines[3].contains("busy"));
    }

    #[test]
    fn says_when_nothing_was_left() {
        let report = json!({ "task": { "id": "t1" }, "resources": [] });
        assert_eq!(render(&report, Style::plain()).len(), 2);
    }
}
