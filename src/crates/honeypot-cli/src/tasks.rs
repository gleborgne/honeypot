//! `honeypot tasks`, `task` and `run`.

use anyhow::anyhow;
use honeypot_i18n::t;
use serde_json::{Value, json};

use crate::args::{RunArgs, TaskAction};
use crate::client::{Client, translate_or};
use crate::resolve::resolve_task;
use crate::watch::Style;
use crate::{items, task_close, task_show, text};

/// The explicit project, or the only added one.
async fn pick_project(client: &Client, project: Option<String>) -> anyhow::Result<String> {
    if let Some(project) = project {
        return Ok(project);
    }
    let list = client.get("/projects").await?;
    let added: Vec<&str> = list
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|p| p.get("added").and_then(Value::as_bool).unwrap_or(false))
                .map(|p| text(p, "id"))
                .collect()
        })
        .unwrap_or_default();
    match added.as_slice() {
        [only] => Ok((*only).to_owned()),
        _ => Err(anyhow!(t!("cli.error.project_needed"))),
    }
}

pub(super) fn kanban_path(project: Option<&str>) -> String {
    match project {
        Some(p) => format!("/projects/{p}/kanban"),
        None => "/kanban".to_owned(),
    }
}

pub(super) async fn tasks(
    client: &Client,
    project: Option<String>,
    closed: bool,
    style: Style,
) -> anyhow::Result<()> {
    let mut path = kanban_path(project.as_deref());
    if closed {
        path.push_str("?include_closed=true");
    }
    let kanban = client.get(&path).await?;
    let mut any = false;
    let mut groups: Vec<(String, &[Value])> = items(&kanban, "columns")
        .iter()
        .map(|column| {
            (
                translate_or("cli.column", text(column, "column")),
                items(column, "tasks"),
            )
        })
        .collect();
    groups.push((t!("cli.tasks.closed"), items(&kanban, "closed")));
    for (name, tasks) in groups {
        if tasks.is_empty() {
            continue;
        }
        any = true;
        println!("{}", style.bold(&format!("{name} ({})", tasks.len())));
        for task in tasks {
            let blocked = if task
                .get("blocked")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                t!("cli.tasks.blocked")
            } else {
                String::new()
            };
            println!(
                "  {}  {}{}{}",
                style.dim(text(task, "id")),
                text(task, "title"),
                style.yellow(&blocked),
                if project.is_none() {
                    style.dim(&format!("  [{}]", text(task, "project")))
                } else {
                    String::new()
                }
            );
        }
    }
    if !any {
        println!("{}", t!("cli.tasks.none"));
    }
    Ok(())
}

pub(super) async fn task(client: &Client, action: TaskAction, style: Style) -> anyhow::Result<()> {
    match action {
        TaskAction::New {
            title,
            project,
            description,
            criteria,
            ticket,
        } => {
            let project = pick_project(client, project).await?;
            let created = client
                .post(
                    &format!("/projects/{project}/tasks"),
                    json!({
                        "title": title,
                        "description": description,
                        "success_criteria": criteria,
                        "ticket_url": ticket,
                    }),
                )
                .await?;
            println!(
                "{}",
                t!(
                    "cli.task.created",
                    id = text(&created, "id"),
                    project = project
                )
            );
        }
        TaskAction::Show { task, project } => {
            let (project, id) = resolve_task(client, &task, project.as_deref()).await?;
            let view = client
                .get(&format!("/projects/{project}/tasks/{id}"))
                .await?;
            for line in task_show::render(&view, style) {
                println!("{line}");
            }
            let attachments = client
                .get(&format!("/projects/{project}/tasks/{id}/attachments"))
                .await?;
            for line in task_show::render_attachments(&attachments, style) {
                println!("{line}");
            }
        }
        TaskAction::Close { task, project } => {
            let (project, id) = resolve_task(client, &task, project.as_deref()).await?;
            let report = client
                .post(&format!("/projects/{project}/tasks/{id}/close"), json!({}))
                .await?;
            for line in task_close::render(&report, style) {
                println!("{line}");
            }
        }
        TaskAction::Reopen { task, project } => {
            let (project, id) = resolve_task(client, &task, project.as_deref()).await?;
            client
                .post(&format!("/projects/{project}/tasks/{id}/reopen"), json!({}))
                .await?;
            println!("{}", t!("cli.task.reopened", id = id));
        }
    }
    Ok(())
}

pub(super) async fn run(client: &Client, args: RunArgs, style: Style) -> anyhow::Result<()> {
    let (project, task) = resolve_task(client, &args.task, args.project.as_deref()).await?;
    let mut body = json!({ "orchestration": args.orchestration, "mode": args.mode });
    if !args.repos.is_empty() {
        body["repos"] = json!(args.repos);
    }
    let execution = client
        .post(
            &format!("/projects/{project}/tasks/{task}/executions"),
            body,
        )
        .await?;
    let status = text(&execution, "status");
    println!(
        "{}",
        style.status(
            status,
            &t!(
                "cli.run.started",
                id = text(&execution, "id"),
                status = translate_or("cli.exec_status", status)
            )
        )
    );
    Ok(())
}
