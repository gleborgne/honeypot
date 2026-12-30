//! The [`TaskHost`] given to the engine: what agents do with the tasks and the settings.
//!
//! An agent reaches its own task and those that share a project with it. For the others it is
//! told that they do not exist. A free chat reaches the tasks of its project (`chat_tasks.rs`).
//! The private notes of the user are never read here.

use std::sync::{Arc, Weak};

use honeypot_core::projection::{TaskBoard, TaskRecord};
use honeypot_core::{ProjectId, TaskId};
use honeypot_engine::tools::{ToolError, ToolErrorCode};
use honeypot_engine::{
    ChatCaller, ChatTaskCall, DocumentCaller, MemoryCaller, TaskDraft, TaskHost, notes,
};
use honeypot_store::MachineSettings;
use jiff::Timestamp;
use serde_json::{Value, json};

use super::runs::api_to_tool;
use super::{chat_tasks, project_conversation, project_memory};
use crate::core::{Core, NewTask, lock};

/// Most tasks one list gives, the last changed first.
const MAX_LISTED: usize = 100;
/// Topic of the note that says who created a task.
pub(super) const ORIGIN_TOPIC: &str = "created-by-an-agent";

struct Host {
    core: Weak<Core>,
    /// Held while a task is created: two calls never make the same one twice.
    creating: std::sync::Mutex<()>,
}

/// Injects the host into the engine (at startup).
pub(crate) fn install(core: &Arc<Core>) {
    core.engine.set_task_host(Arc::new(Host {
        core: Arc::downgrade(core),
        creating: std::sync::Mutex::default(),
    }));
}

fn internal(e: impl std::fmt::Display) -> ToolError {
    ToolError::new(ToolErrorCode::Internal, e.to_string())
}

fn is_reached(board: &TaskBoard, from: &TaskId, to: &TaskId) -> bool {
    if from == to {
        return true;
    }
    let (Some(from), Some(to)) = (board.tasks.get(from), board.tasks.get(to)) else {
        return false;
    };
    to.projects.iter().any(|p| from.projects.contains(p))
}

/// Which tasks a caller reaches.
#[derive(Clone, Copy)]
pub(super) enum Reach<'a> {
    /// An agent: its task, and those that share a project with it.
    Task(&'a TaskId),
    /// A free chat: the tasks of its project.
    Project(&'a ProjectId),
}

impl Reach<'_> {
    pub(super) fn covers(self, board: &TaskBoard, id: &TaskId) -> bool {
        match self {
            Self::Task(from) => is_reached(board, from, id),
            Self::Project(project) => {
                let task = board.tasks.get(id);
                task.is_some_and(|r| r.projects.contains(project))
            }
        }
    }

    fn is_own(self, id: &TaskId) -> bool {
        matches!(self, Self::Task(own) if own == id)
    }
}

/// The task called `name` (its id, or its title) among those `reach` covers. An open one wins
/// over the closed ones.
pub(super) fn find<'a>(
    board: &'a TaskBoard,
    reach: Reach<'_>,
    name: &str,
) -> Result<(&'a TaskId, &'a TaskRecord), ToolError> {
    let reached = || {
        let all = board.tasks.iter();
        all.filter(|(id, _)| reach.covers(board, id))
    };
    if let Some(found) = reached().find(|(id, _)| id.as_str() == name) {
        return Ok(found);
    }
    let same = |title: &str| title.trim().to_lowercase() == name.trim().to_lowercase();
    let mut called: Vec<_> = reached().filter(|(_, r)| same(&r.title)).collect();
    if called.iter().any(|(_, r)| !r.is_closed()) {
        called.retain(|(_, r)| !r.is_closed());
    }
    match called.as_slice() {
        [one] => Ok(*one),
        [] => Err(ToolError::not_found(format!(
            "no task {name:?} in your projects: `list_tasks` gives their ids"
        ))),
        several => {
            let ids: Vec<&str> = several.iter().map(|(id, _)| id.as_str()).collect();
            Err(ToolError::invalid(format!(
                "several tasks are called {name:?}: use the id of one of them ({})",
                ids.join(", ")
            )))
        }
    }
}

/// `todo`, `in_progress`…, or `closed`.
fn state(core: &Core, board: &TaskBoard, id: &TaskId, record: &TaskRecord) -> Value {
    if record.is_closed() {
        return json!("closed");
    }
    json!(board.kanban_column(id, |e| core.exec_status(e)))
}

/// An open task that already has this title: the same call sent again, or two agents with the same
/// request.
pub(super) fn twin<'a>(board: &'a TaskBoard, reach: Reach<'_>, title: &str) -> Option<&'a TaskId> {
    let mut all = board.tasks.iter();
    let found =
        all.find(|(id, r)| !r.is_closed() && r.title.trim() == title && reach.covers(board, id));
    found.map(|(id, _)| id)
}

/// The open tasks `reach` covers, or the closed ones, the last changed first.
pub(super) fn listed(core: &Core, board: &TaskBoard, reach: Reach<'_>, closed: bool) -> Value {
    let mut tasks: Vec<(&TaskId, &TaskRecord)> = board
        .tasks
        .iter()
        .filter(|(id, r)| r.is_closed() == closed && reach.covers(board, id))
        .collect();
    tasks.sort_by_key(|(_, r)| std::cmp::Reverse(r.updated_at));
    let not_listed = tasks.len().saturating_sub(MAX_LISTED);
    let rows: Vec<Value> = tasks
        .into_iter()
        .take(MAX_LISTED)
        .map(|(id, r)| {
            json!({
                "id": id,
                "title": r.title,
                "state": state(core, board, id, r),
                "projects": r.projects,
                "yours": reach.is_own(id),
                "updated_at": r.updated_at,
            })
        })
        .collect();
    json!({ "tasks": rows, "not_listed": not_listed })
}

/// All that is said of one task.
pub(super) fn described(
    core: &Core,
    board: &TaskBoard,
    reach: Reach<'_>,
    id: &TaskId,
    record: &TaskRecord,
) -> Result<Value, ToolError> {
    let runs: Vec<Value> = record
        .executions
        .iter()
        .map(|run| {
            let live = core.engine.agents(&run.execution).into_iter();
            let agents: Vec<Value> = live
                .filter(|a| a.status.is_live())
                .map(|a| {
                    json!({
                        "address": format!("{} of {}", a.id, run.execution),
                        "name": a.label.unwrap_or(a.name),
                        "status": a.status,
                    })
                })
                .collect();
            json!({
                "id": run.execution,
                "orchestration": run.orchestration,
                "status": core.exec_status(&run.execution),
                "live_agents": agents,
            })
        })
        .collect();
    let folder = core.task(id).map_err(api_to_tool)?;
    Ok(json!({
        "id": id,
        "title": record.title,
        "yours": reach.is_own(id),
        "state": state(core, board, id, record),
        "projects": record.projects,
        "description": record.description,
        "success_criteria": record.success_criteria,
        "ticket_url": record.ticket_url,
        "depends_on": record.depends_on,
        "created_at": record.created_at,
        "runs": runs,
        "notes": notes::read(&folder.folder.notes(), None)?,
    }))
}

impl Host {
    fn core(&self) -> Result<Arc<Core>, ToolError> {
        self.core
            .upgrade()
            .ok_or_else(|| ToolError::refused("the service is stopping"))
    }
}

/// Says in the task who wrote `text`: its readers may be in another task.
fn sign(
    core: &Core,
    board: &TaskBoard,
    by: &DocumentCaller,
    task: &TaskId,
    topic: &str,
    text: &str,
) -> Result<(), ToolError> {
    let dir = core.task(task).map_err(api_to_tool)?.folder.notes();
    let mut author = format!("{} of {}", by.agent.agent, by.agent.execution);
    if *task != by.task {
        let title = board.tasks.get(&by.task).map_or("", |r| r.title.as_str());
        author.push_str(&format!(", task \"{title}\" ({})", by.task));
    }
    notes::write(&dir, topic, &author, Timestamp::now(), text).map(|_| ())
}

impl TaskHost for Host {
    fn create(&self, by: &DocumentCaller, draft: TaskDraft) -> Result<TaskId, ToolError> {
        if draft.title.is_empty() {
            return Err(ToolError::invalid("the title is empty"));
        }
        let core = self.core()?;
        let _guard = lock(&self.creating);
        let board = core.board();
        let mine = board
            .tasks
            .get(&by.task)
            .ok_or_else(|| ToolError::not_found(format!("task {}", by.task)))?;
        let (projects, groups) = match draft.project {
            None => (mine.own_projects.clone(), mine.groups.clone()),
            Some(project) => {
                let project = ProjectId::from(project.trim());
                if !mine.projects.contains(&project) {
                    let ids: Vec<&str> = mine.projects.iter().map(|p| p.as_str()).collect();
                    return Err(ToolError::invalid(format!(
                        "`project` is one of the projects of your task: {}",
                        ids.join(", ")
                    )));
                }
                (vec![project], Vec::new())
            }
        };
        if let Some(id) = twin(&board, Reach::Task(&by.task), &draft.title) {
            return Err(ToolError::refused(format!(
                "an open task already has this title: {id}. Read it with `read_task`, or add to \
                 it with `add_task_note`"
            )));
        }
        let task = core
            .create_task(NewTask {
                title: draft.title,
                projects,
                groups,
                description: draft.description,
                success_criteria: draft.success_criteria,
                ticket_url: None,
                external_content: false,
            })
            .map_err(api_to_tool)?;
        // The task is there: a note that cannot be written does not undo it.
        let origin = "This agent created this task.";
        if let Err(e) = sign(&core, &board, by, &task, ORIGIN_TOPIC, origin) {
            tracing::warn!(%task, error = %e, "noting who created a task");
        }
        Ok(task)
    }

    fn list(&self, by: &DocumentCaller, closed: bool) -> Result<Value, ToolError> {
        let core = self.core()?;
        let board = core.board();
        Ok(listed(&core, &board, Reach::Task(&by.task), closed))
    }

    fn read(&self, by: &DocumentCaller, task: Option<&str>) -> Result<Value, ToolError> {
        let core = self.core()?;
        let board = core.board();
        let reach = Reach::Task(&by.task);
        let (id, record) = find(&board, reach, task.unwrap_or(by.task.as_str()))?;
        described(&core, &board, reach, id, record)
    }

    fn note(
        &self,
        by: &DocumentCaller,
        task: &str,
        topic: &str,
        text: &str,
    ) -> Result<TaskId, ToolError> {
        let core = self.core()?;
        let board = core.board();
        let (id, _) = find(&board, Reach::Task(&by.task), task)?;
        sign(&core, &board, by, id, topic, text)?;
        Ok(id.clone())
    }

    fn settings(&self, by: &DocumentCaller) -> Result<Value, ToolError> {
        let core = self.core()?;
        let machine = MachineSettings::load(&core.layout).map_err(internal)?;
        let catalog = core.catalog();
        let projects: Vec<Value> = core
            .covered_projects(&by.task)
            .iter()
            .filter_map(|id| {
                let config = &catalog.projects.get(id.as_str())?.config.value;
                Some(json!({
                    "id": id,
                    "name": config.name,
                    "repos": config.repos,
                    "max_agents": config.max_agents,
                    "default_orchestration": config.default_orchestration,
                    "permissions": config.permissions,
                    "learned_permissions": config.learned_permissions,
                }))
            })
            .collect();
        // Named one by one: a new setting is not shown before somebody decides it may be. The
        // ways in of the phones are left out.
        Ok(json!({
            "machine": {
                "language": machine.language,
                "notifications": machine.notifications,
                "harness_limits": machine.harness_limits,
                "long_wait_minutes": machine.long_wait_minutes,
                "stall_alerts": machine.stall_alerts,
                "limits_warn_from": machine.limits_warn_from,
                "resume_on_reset": machine.resume_on_reset,
                "roles": machine.roles,
                "concierge": machine.concierge,
            },
            "projects": projects,
        }))
    }

    fn for_chat(&self, by: &ChatCaller, call: ChatTaskCall) -> Result<Value, ToolError> {
        let core = self.core()?;
        match call {
            ChatTaskCall::Create(draft) if project_conversation::is_talk(&core, by) => {
                project_conversation::suggest_task(&core, by, draft)
            }
            ChatTaskCall::AddPoint { task, text } if project_conversation::is_talk(&core, by) => {
                project_conversation::suggest_message(&core, by, &task, text)
            }
            ChatTaskCall::Create(draft) => {
                let _guard = lock(&self.creating);
                chat_tasks::create(&core, by, draft)
            }
            ChatTaskCall::List { closed } => {
                let reach = Reach::Project(&by.project);
                Ok(listed(&core, &core.board(), reach, closed))
            }
            ChatTaskCall::Read { task } => chat_tasks::read(&core, by, &task),
            ChatTaskCall::AddPoint { task, text } => chat_tasks::add_point(&core, by, &task, text),
            ChatTaskCall::ProposeMemory { fact } => {
                let by = MemoryCaller {
                    project: by.project.clone(),
                    author: "chat".to_owned(),
                    task: None,
                };
                project_memory::propose(&core, &by, &fact)
            }
            ChatTaskCall::SearchMemory { query } => {
                project_memory::search(&core, &by.project, &query)
            }
        }
    }

    fn propose_memory(&self, by: &MemoryCaller, fact: &str) -> Result<Value, ToolError> {
        project_memory::propose(&*self.core()?, by, fact)
    }

    fn search_memory(&self, project: &ProjectId, query: &str) -> Result<Value, ToolError> {
        project_memory::search(&*self.core()?, project, query)
    }

    fn memory_index(&self, project: &ProjectId) -> String {
        self.core
            .upgrade()
            .map_or(String::new(), |core| project_memory::index(&core, project))
    }

    fn reaches(&self, from: &TaskId, to: &TaskId) -> bool {
        self.core
            .upgrade()
            .is_some_and(|core| is_reached(&core.board(), from, to))
    }
}
