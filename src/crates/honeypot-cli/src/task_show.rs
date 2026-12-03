//! `honeypot task show`: prints one task and its executions.

use honeypot_i18n::t;
use serde_json::Value;

use crate::client::translate_or;
use crate::watch::Style;
use crate::{items, text};

/// Builds the lines to print for a `TaskView` JSON value (`GET .../tasks/{id}`).
///
/// The execution summaries of the API carry `created_at`, not a start time: that is the
/// time shown for each execution. Dates are printed as the API sends them (RFC 3339, UTC).
pub fn render(task: &Value, style: Style) -> Vec<String> {
    let mut lines = vec![
        style.bold(text(task, "title")),
        style.dim(text(task, "id")),
        t!("cli.task.project", project = text(task, "project")),
    ];

    let blocked = task
        .get("blocked")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let mut status = t!(
        "cli.task.status",
        status = translate_or("cli.column", text(task, "column"))
    );
    if blocked {
        status.push_str(&style.yellow(&t!("cli.tasks.blocked")));
    }
    // `latest_execution` is an execution id: look its status up in the `executions` list.
    let latest = text(task, "latest_execution");
    let latest_status = items(task, "executions")
        .iter()
        .find(|execution| text(execution, "id") == latest)
        .map(|execution| text(execution, "status"))
        .filter(|raw| !latest.is_empty() && !raw.is_empty());
    if let Some(raw) = latest_status {
        status.push_str(" · ");
        status.push_str(&t!(
            "cli.task.last_execution",
            status = style.status(raw, &translate_or("cli.exec_status", raw))
        ));
    }
    lines.push(status);
    if let Some(parent) = task.get("parent").filter(|p| p.is_object()) {
        let title = match text(parent, "title") {
            "" => text(parent, "task"),
            title => title,
        };
        lines.push(t!(
            "cli.task.parent",
            title = title,
            project = text(parent, "project"),
            task = text(parent, "task")
        ));
        let key = text(parent, "key");
        if !key.is_empty() {
            lines.push(style.dim(&t!("cli.task.parent_key", key = key)));
        }
    }
    let closed_at = text(task, "closed_at");
    if !closed_at.is_empty() {
        lines.push(style.dim(&t!("cli.task.closed_at", at = closed_at)));
    }

    let ticket = text(task, "ticket_url");
    if !ticket.is_empty() {
        lines.push(t!("cli.task.ticket", url = ticket));
    }

    lines.push(t!("cli.task.description"));
    let description = text(task, "description");
    if description.trim().is_empty() {
        lines.push(none_line());
    } else {
        lines.extend(description.lines().map(|line| format!("  {line}")));
    }

    lines.push(t!("cli.task.criteria"));
    bullet_list(&mut lines, items(task, "success_criteria"));

    lines.push(t!("cli.task.dependencies"));
    bullet_list(&mut lines, items(task, "depends_on"));

    let executions = items(task, "executions");
    lines.push(t!("cli.task.executions", count = executions.len()));
    if executions.is_empty() {
        lines.push(format!("  {}", t!("cli.task.no_executions")));
    }
    for execution in executions {
        let raw = execution
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let status = if raw.is_empty() {
            "-".to_owned()
        } else {
            style.status(raw, &translate_or("cli.exec_status", raw))
        };
        lines.push(format!(
            "  {}",
            t!(
                "cli.task.execution_line",
                id = text(execution, "id"),
                orchestration = text(execution, "orchestration"),
                status = status,
                started = text(execution, "created_at")
            )
        ));
    }
    lines
}

/// Lines for the images pasted into the description (`GET .../tasks/{id}/attachments`),
/// printed after the task itself; nothing when it has none.
pub fn render_attachments(view: &Value, style: Style) -> Vec<String> {
    let attachments = items(view, "attachments");
    if attachments.is_empty() {
        return Vec::new();
    }
    let mut lines = vec![t!("cli.task.attachments", count = attachments.len())];
    for attachment in attachments {
        let size = attachment.get("size").and_then(Value::as_u64).unwrap_or(0);
        lines.push(format!(
            "  - {} {}",
            text(attachment, "path"),
            style.dim(&format!("({} KiB)", size.div_ceil(1024)))
        ));
    }
    lines
}

/// Lines for the workstreams of a task (`GET .../tasks/{id}/workstreams`), printed after
/// the task itself; nothing when the task has none.
pub fn render_workstreams(view: &Value, style: Style) -> Vec<String> {
    let workstreams = items(view, "workstreams");
    if workstreams.is_empty() {
        return Vec::new();
    }
    let mut lines = vec![t!("cli.task.workstreams", count = workstreams.len())];
    for workstream in workstreams {
        let key = match text(workstream, "key") {
            "" => "-",
            key => key,
        };
        let family = text(workstream, "family");
        let state = translate_or("cli.family", family);
        let state = match workstream.get("status").and_then(Value::as_str) {
            Some(raw) => format!("{state} ({})", translate_or("cli.exec_status", raw)),
            None => state,
        };
        let done = workstream
            .get("steps_done")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let total = workstream
            .get("steps_total")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let mut progress = format!("{done}/{total}");
        let step = text(workstream, "current_step");
        if !step.is_empty() {
            progress.push_str(&format!(" · {step}"));
        }
        lines.push(format!(
            "  {}",
            t!(
                "cli.task.workstream_line",
                key = key,
                title = text(workstream, "title"),
                project = text(workstream, "project"),
                state = match family {
                    "your_turn" => style.magenta_bold(&state),
                    "problem" => style.red(&state),
                    "done" => style.green(&state),
                    _ => style.cyan(&state),
                },
                progress = progress
            )
        ));
        if workstream
            .get("launch_pending")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            lines.push(format!(
                "    {}",
                style.yellow(&t!("cli.task.workstream_launch"))
            ));
        }
        if let Some(note) = workstream.get("last_progress").filter(|p| p.is_object()) {
            lines.push(format!(
                "    {}",
                style.dim(&t!("cli.task.workstream_note", note = text(note, "note")))
            ));
        }
        for pr in items(workstream, "pull_requests")
            .iter()
            .filter_map(Value::as_str)
        {
            lines.push(format!("    {pr}"));
        }
    }
    lines
}

fn none_line() -> String {
    format!("  {}", t!("cli.task.none"))
}

/// One indented line per string value, or the "none" text when there is nothing to list.
fn bullet_list(lines: &mut Vec<String>, values: &[Value]) {
    let values: Vec<&str> = values.iter().filter_map(Value::as_str).collect();
    if values.is_empty() {
        lines.push(none_line());
    }
    lines.extend(values.iter().map(|value| format!("  - {value}")));
}

#[cfg(test)]
mod tests {
    use std::sync::{Mutex, MutexGuard, PoisonError};

    use serde_json::json;

    use super::*;

    /// The locale is process-wide and tests run in parallel: serialize them.
    static LOCALE: Mutex<()> = Mutex::new(());

    fn in_locale(locale: &str) -> MutexGuard<'static, ()> {
        let guard = LOCALE.lock().unwrap_or_else(PoisonError::into_inner);
        honeypot_i18n::set_locale(locale);
        guard
    }

    fn render_plain(task: &Value) -> String {
        render(task, Style::plain()).join("\n")
    }

    fn full_task() -> Value {
        json!({
            "id": "01abc-task",
            "project": "demo",
            "title": "Add a login page",
            "description": "First line\nSecond line",
            "success_criteria": ["It builds", "It is tested"],
            "ticket_url": "https://example.com/ticket/42",
            "depends_on": ["01def-other"],
            "blocked": false,
            "column": "in_progress",
            "latest_execution": "exec-2",
            "executions": [
                {
                    "id": "exec-1",
                    "orchestration": "plan-and-build",
                    "status": "failed",
                    "created_at": "2026-12-01T08:00:00Z"
                },
                {
                    "id": "exec-2",
                    "orchestration": "review",
                    "status": "running",
                    "created_at": "2026-12-01T09:30:00Z"
                }
            ]
        })
    }

    #[test]
    fn full_task_renders_every_field_in_english() {
        let _guard = in_locale("en");
        let out = render_plain(&full_task());
        for expected in [
            "Add a login page",
            "01abc-task",
            "project: demo",
            "status: In progress",
            "last run: running",
            "ticket: https://example.com/ticket/42",
            "  First line",
            "  Second line",
            "success criteria:",
            "  - It builds",
            "  - It is tested",
            "depends on:",
            "  - 01def-other",
            "runs (2):",
            "exec-1  plan-and-build  failed  2026-12-01T08:00:00Z",
            "exec-2  review  running  2026-12-01T09:30:00Z",
        ] {
            assert!(out.contains(expected), "missing {expected:?} in:\n{out}");
        }
    }

    #[test]
    fn full_task_renders_in_french() {
        let _guard = in_locale("fr");
        let out = render_plain(&full_task());
        for expected in [
            "projet : demo",
            "statut : En cours",
            "dernière exécution : en cours",
            "ticket : https://example.com/ticket/42",
            "critères de réussite :",
            "dépend de :",
            "exécutions (2) :",
            "exec-1  plan-and-build  en échec  2026-12-01T08:00:00Z",
        ] {
            assert!(out.contains(expected), "missing {expected:?} in:\n{out}");
        }
        honeypot_i18n::set_locale("en");
    }

    #[test]
    fn empty_sections_use_the_none_text() {
        let _guard = in_locale("en");
        let task = json!({
            "id": "t1", "project": "demo", "title": "Bare task", "description": "",
            "success_criteria": [], "depends_on": [], "ticket_url": null,
            "column": "todo", "executions": []
        });
        let out = render_plain(&task);
        assert!(!out.contains("ticket"), "unexpected ticket line:\n{out}");
        assert!(!out.contains("last run"), "unexpected line:\n{out}");
        assert_eq!(out.matches("  none").count(), 3, "in:\n{out}");
        assert!(out.contains("runs (0):"));
        assert!(out.contains("  no run yet"));
    }

    #[test]
    fn blocked_task_shows_the_badge() {
        let _guard = in_locale("en");
        let out = render_plain(&json!({ "title": "T", "column": "todo", "blocked": true }));
        assert!(out.contains("status: To do (blocked)"), "in:\n{out}");
    }

    #[test]
    fn unknown_status_falls_back_to_raw_value() {
        let _guard = in_locale("en");
        let task = json!({
            "title": "T",
            "executions": [
                { "id": "e1", "orchestration": "o", "status": "weird", "created_at": "now" },
                { "id": "e2", "orchestration": "o", "status": null, "created_at": "now" }
            ]
        });
        let out = render_plain(&task);
        assert!(out.contains("e1  o  weird  now"), "in:\n{out}");
        assert!(out.contains("e2  o  -  now"), "in:\n{out}");
    }

    #[test]
    fn unknown_latest_execution_is_omitted() {
        let _guard = in_locale("en");
        let task = json!({
            "title": "T",
            "column": "todo",
            "latest_execution": "ghost",
            "executions": [
                { "id": "e1", "orchestration": "o", "status": "failed", "created_at": "now" }
            ]
        });
        let out = render_plain(&task);
        assert!(!out.contains("last run"), "in:\n{out}");
        assert!(out.contains("status: To do\n"), "in:\n{out}");
    }

    fn workstreams_view() -> Value {
        json!({
            "project": "demo",
            "task": "parent-1",
            "workstreams": [
                {
                    "project": "api", "task": "child-1", "key": "api-auth",
                    "title": "Auth endpoint", "family": "runs", "status": "running",
                    "steps_done": 1, "steps_total": 3, "current_step": "build",
                    "launch_pending": false,
                    "last_progress": { "agent": "dev", "note": "tests written", "at": "now" },
                    "pull_requests": ["https://example.com/pr/7"]
                },
                {
                    "project": "web", "task": "child-2", "title": "Login form",
                    "family": "your_turn", "status": null, "steps_done": 0,
                    "steps_total": 0, "launch_pending": true, "pull_requests": []
                }
            ]
        })
    }

    #[test]
    fn workstreams_and_parent_render_in_english() {
        let _guard = in_locale("en");
        let out = render_workstreams(&workstreams_view(), Style::plain()).join("\n");
        for expected in [
            "workstreams (2):",
            "api-auth  Auth endpoint  api  running (running)  1/3 · build",
            "last note: tests written",
            "https://example.com/pr/7",
            "-  Login form  web  your turn  0/0",
            "launch waiting for approval",
        ] {
            assert!(out.contains(expected), "missing {expected:?} in:\n{out}");
        }
        let task = json!({
            "title": "Child",
            "parent": { "project": "demo", "task": "p1", "title": "Parent", "key": "k1" }
        });
        let out = render_plain(&task);
        assert!(
            out.contains("workstream of: Parent (demo · p1)"),
            "in:\n{out}"
        );
        assert!(out.contains("workstream key: k1"), "in:\n{out}");
    }

    #[test]
    fn workstreams_render_in_french() {
        let _guard = in_locale("fr");
        let out = render_workstreams(&workstreams_view(), Style::plain()).join("\n");
        assert!(out.contains("chantiers (2) :"), "in:\n{out}");
        assert!(out.contains("à vous"), "in:\n{out}");
        assert!(out.contains("lancement en attente d'accord"), "in:\n{out}");
        honeypot_i18n::set_locale("en");
    }

    #[test]
    fn no_workstream_prints_nothing() {
        let _guard = in_locale("en");
        assert!(render_workstreams(&json!({ "workstreams": [] }), Style::plain()).is_empty());
    }

    #[test]
    fn missing_fields_do_not_panic() {
        let _guard = in_locale("en");
        assert!(!render(&json!({}), Style::plain()).is_empty());
    }
}
