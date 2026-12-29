//! The tools of a free chat on the tasks of its project (see [`crate::tasks`]). A chat has no
//! execution: its calls do not go through the tools of a run.

use honeypot_core::{ChatId, ProjectId};
use honeypot_mcp::{CallerIdentity, Role, TaskCall, ToolError, ToolResult};
use serde_json::Value;

use crate::tasks::{ChatCaller, ChatTaskCall, TaskDraft};

use super::McpBackend;
use super::mapping::to_mcp_error;

pub(super) fn chat_request(call: TaskCall) -> ToolResult<ChatTaskCall> {
    match call {
        TaskCall::Create(r) => Ok(ChatTaskCall::Create(TaskDraft {
            title: r.title.trim().to_owned(),
            description: r.description.trim().to_owned(),
            success_criteria: r.success_criteria,
            project: r.project.filter(|p| !p.trim().is_empty()),
        })),
        TaskCall::List(r) => Ok(ChatTaskCall::List { closed: r.closed }),
        TaskCall::Read(r) => match r.task.filter(|t| !t.trim().is_empty()) {
            Some(task) => Ok(ChatTaskCall::Read { task }),
            None => Err(ToolError::Invalid(
                "a chat has no task of its own: say which `task`, `list_tasks` gives their ids"
                    .to_owned(),
            )),
        },
        TaskCall::ProposeMemory(r) => Ok(ChatTaskCall::ProposeMemory { fact: r.fact }),
        TaskCall::SearchMemory(r) => Ok(ChatTaskCall::SearchMemory { query: r.query }),
        TaskCall::Note(_) | TaskCall::Settings(_) => {
            Err(ToolError::Forbidden("not for a chat".to_owned()))
        }
    }
}

impl McpBackend {
    pub(super) async fn chat_call(
        &self,
        caller: &CallerIdentity,
        call: ChatTaskCall,
    ) -> ToolResult<Value> {
        if caller.role != Role::Chat {
            return Err(ToolError::Forbidden("this is for a chat".to_owned()));
        }
        let host = self
            .services()?
            .task_host()
            .ok_or_else(|| ToolError::Failed("the tasks are not available here".to_owned()))?;
        let by = ChatCaller {
            chat: ChatId::from(caller.execution.as_str()),
            project: ProjectId::from(caller.project.as_str()),
        };
        // It reads journals and may wait for the task to be free.
        tokio::task::spawn_blocking(move || host.for_chat(&by, call))
            .await
            .map_err(|e| ToolError::Failed(e.to_string()))?
            .map_err(to_mcp_error)
    }
}
