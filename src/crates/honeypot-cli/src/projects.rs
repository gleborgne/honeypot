//! `honeypot projects`: list, add, remove.

use honeypot_i18n::t;
use serde_json::{Value, json};

use crate::args::ProjectAction;
use crate::client::Client;
use crate::text;

pub(super) async fn projects(client: &Client, action: Option<ProjectAction>) -> anyhow::Result<()> {
    match action {
        Some(ProjectAction::Add { id }) => {
            let reply = client.post("/projects", json!({ "id": id })).await?;
            let created = reply
                .get("created")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let key = if created {
                "cli.projects.added"
            } else {
                "cli.projects.already_added"
            };
            println!("{}", honeypot_i18n::translate(key, &[("id", id)]));
        }
        Some(ProjectAction::Remove { id }) => {
            client.delete(&format!("/projects/{id}")).await?;
            println!("{}", t!("cli.projects.removed", id = id));
        }
        None => {
            let list = client.get("/projects").await?;
            let list = list.as_array().cloned().unwrap_or_default();
            if list.is_empty() {
                println!("{}", t!("cli.projects.none"));
            }
            for p in &list {
                let added = p.get("added").and_then(Value::as_bool).unwrap_or(false);
                let in_catalog = p.get("in_catalog").and_then(Value::as_bool).unwrap_or(true);
                let state = match (added, in_catalog) {
                    (_, false) => t!("cli.projects.state_missing"),
                    (true, _) => t!("cli.projects.state_added"),
                    (false, _) => t!("cli.projects.state_available"),
                };
                println!(
                    "{}",
                    t!(
                        "cli.projects.line",
                        id = text(p, "id"),
                        state = state,
                        tasks = p.get("tasks").and_then(Value::as_u64).unwrap_or(0)
                    )
                );
            }
        }
    }
    Ok(())
}
