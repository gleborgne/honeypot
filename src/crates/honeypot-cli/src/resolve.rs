//! Finding a task, a request or an execution from a unique identifier prefix.

use anyhow::anyhow;
use honeypot_i18n::t;
use serde_json::Value;

use crate::client::Client;
use crate::tasks::kanban_path;
use crate::{items, prefix, text};

/// Finds a task by identifier or unique identifier prefix in the global kanban, closed
/// tasks included.
pub(super) async fn resolve_task(
    client: &Client,
    wanted: &str,
    project: Option<&str>,
) -> anyhow::Result<(String, String)> {
    let kanban = client
        .get(&format!("{}?include_closed=true", kanban_path(project)))
        .await?;
    let tasks: Vec<&Value> = items(&kanban, "columns")
        .iter()
        .flat_map(|column| items(column, "tasks"))
        .chain(items(&kanban, "closed"))
        .collect();
    match prefix::resolve(wanted, tasks.iter().map(|task| text(task, "id"))) {
        prefix::Resolved::One(id) => {
            let project = tasks
                .iter()
                .find(|task| text(task, "id") == id)
                .map(|task| text(task, "project").to_owned())
                .unwrap_or_default();
            Ok((project, id))
        }
        prefix::Resolved::None => Err(anyhow!(t!("cli.error.unknown_task", task = wanted))),
        prefix::Resolved::Ambiguous(_) => {
            Err(anyhow!(t!("cli.error.ambiguous_task", task = wanted)))
        }
    }
}

/// Finds a pending request by identifier or unique prefix in the inbox.
pub(super) async fn resolve_request(client: &Client, wanted: &str) -> anyhow::Result<String> {
    let inbox = client.get("/inbox").await?;
    let ids = items(&inbox, "items").iter().map(|i| text(i, "request"));
    match prefix::resolve(wanted, ids) {
        prefix::Resolved::One(id) => Ok(id),
        prefix::Resolved::None => Err(anyhow!(t!("api.error.unknown_request"))),
        prefix::Resolved::Ambiguous(ids) => Err(anyhow!(t!(
            "cli.error.ambiguous_request",
            request = wanted,
            matches = ids.join(", ")
        ))),
    }
}

/// Finds an execution by identifier or unique prefix among the latest execution of each
/// task and the live executions. An unknown value is passed through: the service answers.
pub(super) async fn resolve_execution(client: &Client, wanted: &str) -> anyhow::Result<String> {
    let kanban = client.get("/kanban").await?;
    let status = client.get("/status").await?;
    let mut ids: Vec<&str> = Vec::new();
    for column in items(&kanban, "columns") {
        for task in items(column, "tasks") {
            ids.push(text(task, "latest_execution"));
        }
    }
    ids.extend(
        items(&status, "live_executions")
            .iter()
            .filter_map(Value::as_str),
    );
    ids.retain(|id| !id.is_empty());
    match prefix::resolve(wanted, ids) {
        prefix::Resolved::One(id) => Ok(id),
        prefix::Resolved::None => Ok(wanted.to_owned()),
        prefix::Resolved::Ambiguous(ids) => Err(anyhow!(t!(
            "cli.error.ambiguous_execution",
            execution = wanted,
            matches = ids.join(", ")
        ))),
    }
}
