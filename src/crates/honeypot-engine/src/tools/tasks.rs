//! The tools on the tasks and the settings (see [`crate::tasks`]).

use serde_json::{Value, json};

use crate::execution::ctx::ExecutionCtx;
use crate::tasks::{MemoryCaller, TaskDraft};

use super::{AgentInfo, ToolError, ToolRequest, ToolResponse};

/// Topic of a note that gives none.
const DEFAULT_TOPIC: &str = "from-other-agents";

fn facts(facts: Value) -> ToolResponse {
    ToolResponse::Facts { facts }
}

pub(super) fn run(
    ctx: &ExecutionCtx,
    me: &AgentInfo,
    request: ToolRequest,
) -> Result<ToolResponse, ToolError> {
    let host = ctx
        .services
        .task_host()
        .ok_or_else(|| ToolError::refused("the tasks are not available here"))?;
    let by = ctx.document_caller(&me.id);
    match request {
        ToolRequest::CreateTask {
            title,
            description,
            success_criteria,
            project,
        } => {
            let draft = TaskDraft {
                title: title.trim().to_owned(),
                description: description.trim().to_owned(),
                success_criteria,
                project: project.filter(|p| !p.trim().is_empty()),
            };
            Ok(facts(json!({ "task": host.create(&by, draft)? })))
        }
        ToolRequest::ListTasks { closed } => host.list(&by, closed).map(facts),
        ToolRequest::ReadTask { task } => {
            let task = task.as_deref().map(str::trim).filter(|t| !t.is_empty());
            host.read(&by, task).map(facts)
        }
        ToolRequest::AddTaskNote { task, text, topic } => {
            let topic = topic.as_deref().filter(|t| !t.trim().is_empty());
            let task = host.note(&by, task.trim(), topic.unwrap_or(DEFAULT_TOPIC), &text)?;
            Ok(facts(json!({ "task": task })))
        }
        ToolRequest::ProposeMemory { fact } => {
            let by = MemoryCaller {
                project: ctx.project.clone(),
                author: me.label.clone().unwrap_or_else(|| me.name.clone()),
                task: Some(ctx.task.id.clone()),
            };
            host.propose_memory(&by, &fact).map(facts)
        }
        ToolRequest::SearchMemory { query } => host.search_memory(&ctx.project, &query).map(facts),
        ToolRequest::ReadSettings => {
            let mut settings = host.settings(&by)?;
            settings["you"] = json!({
                "agent": me.id,
                "run": ctx.id,
                "task": ctx.task.id,
                "full_access": ctx.has_full_access(&me.id),
            });
            Ok(facts(settings))
        }
        _ => Err(ToolError::invalid("this tool does nothing here")),
    }
}
