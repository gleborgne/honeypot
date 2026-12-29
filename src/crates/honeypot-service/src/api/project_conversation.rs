//! The conversation of a project (spec §9): one chat that only reads the project, and whose
//! ideas become cards. A card creates a task or writes to one once the user clicked on it.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use honeypot_config::resolve::ResolvedAgent;
use honeypot_config::review_run::only_reads;
use honeypot_core::project_conversation::{
    Card, CardAction, CardState, ConversationView, ProjectConversation, TaskNews,
};
use honeypot_core::{ChatId, HarnessKind, KanbanColumn, ProjectId, TaskId};
use honeypot_engine::tools::ToolError;
use honeypot_engine::{ChatCaller, TaskDraft};
use honeypot_store::{read_json, write_json};
use serde::Deserialize;
use serde_json::{Value, json};

use super::agent_tasks::{Reach, find, twin};
use super::chats::{self, CreateBody};
use super::repeats::launch_repeat;
use super::runs::api_to_tool;
use super::{ApiJson, points, project_id, write_about_pull};
use crate::AppState;
use crate::core::{Core, Frame, NewTask, lock};
use crate::error::{ApiError, ApiResult};

/// Held to read, change and write the file of a project. Never across an `.await`.
static WRITING: Mutex<()> = Mutex::new(());

/// News the user reads in the conversation, the last ones.
const MAX_NEWS: usize = 10;

/// Added to the instructions of the chat agent.
const ROLE: &str = "\
You are the conversation of this project in HoneyPot. The user tells you what they want for the \
project; you turn it into work for other agents. You do no work yourself: you only read.

- Read the tasks first (`list_tasks`, `read_task`): what the user asks may belong to one.
- For something to add to an open task, call `add_point`. For new work, call `create_task`: one \
task per subject, a short title, a description another agent can start from, and success criteria.
- Both only show the user a card. Nothing is created, sent or started before they click on it: \
never say it is done. Do not repeat in your answer what the card says.
- If what they want is not clear, ask one short question instead of guessing.
- Answer in the language of the user, in two or three short sentences.";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/projects/{project}/conversation",
            get(read).post(start).delete(forget),
        )
        .route(
            "/projects/{project}/conversation/cards/{card}/accept",
            post(accept),
        )
        .route(
            "/projects/{project}/conversation/cards/{card}/dismiss",
            post(dismiss),
        )
}

fn file_of(core: &Core, project: &ProjectId) -> PathBuf {
    core.layout.project_dir(project).join("conversation.json")
}

fn load(core: &Core, project: &ProjectId) -> ApiResult<ProjectConversation> {
    let found = read_json(&file_of(core, project)).map_err(ApiError::internal)?;
    Ok(found.unwrap_or_default())
}

fn change<T>(
    core: &Core,
    project: &ProjectId,
    change: impl FnOnce(&mut ProjectConversation) -> ApiResult<T>,
) -> ApiResult<T> {
    let done = {
        let _guard = lock(&WRITING);
        let mut talk = load(core, project)?;
        let done = change(&mut talk)?;
        write_json(&file_of(core, project), &talk).map_err(ApiError::internal)?;
        done
    };
    core.publish(Frame::ProjectSheetChanged {
        project: project.clone(),
    });
    Ok(done)
}

/// The chat that is the conversation of the project.
pub(super) fn chat_of(core: &Core, project: &ProjectId) -> Option<ChatId> {
    load(core, project).ok()?.chat
}

pub(super) fn is_talk(core: &Core, by: &ChatCaller) -> bool {
    chat_of(core, &by.project).as_ref() == Some(&by.chat)
}

/// The agent of the chat, made to prepare work and nothing else.
pub(super) fn prepare(agent: &mut ResolvedAgent) {
    only_reads(agent);
    agent.instructions = Some(match agent.instructions.take() {
        Some(own) => format!("{own}\n\n{ROLE}"),
        None => ROLE.to_owned(),
    });
}

fn suggest(core: &Core, by: &ChatCaller, action: CardAction) -> Result<Value, ToolError> {
    let at = core.now();
    let card = change(core, &by.project, |talk| {
        if let Some(same) = talk.same(&action) {
            return Ok(same.id.clone());
        }
        let id = TaskId::new().to_string();
        talk.suggest(Card {
            id: id.clone(),
            at,
            action,
            state: CardState::Waiting,
        });
        Ok(id)
    })
    .map_err(api_to_tool)?;
    Ok(json!({ "card": card, "state": "shown to the user, who decides" }))
}

pub(super) fn suggest_task(
    core: &Core,
    by: &ChatCaller,
    draft: TaskDraft,
) -> Result<Value, ToolError> {
    if draft.title.is_empty() {
        return Err(ToolError::invalid("the title is empty"));
    }
    if let Some(id) = twin(&core.board(), Reach::Project(&by.project), &draft.title) {
        return Err(ToolError::refused(format!(
            "an open task already has this title: {id}. Add to it with `add_point`"
        )));
    }
    let action = CardAction::NewTask {
        title: draft.title,
        description: draft.description,
        success_criteria: draft.success_criteria,
    };
    suggest(core, by, action)
}

pub(super) fn suggest_message(
    core: &Core,
    by: &ChatCaller,
    task: &str,
    text: String,
) -> Result<Value, ToolError> {
    let text = text.trim().to_owned();
    if text.is_empty() {
        return Err(ToolError::invalid("the text is empty"));
    }
    let action = {
        let board = core.board();
        let (id, record) = find(&board, Reach::Project(&by.project), task.trim())?;
        if record.is_closed() {
            return Err(ToolError::refused("this task is closed: suggest a new one"));
        }
        CardAction::Message {
            task: id.clone(),
            task_title: record.title.clone(),
            text,
        }
    };
    suggest(core, by, action)
}

/// What the tasks of the project became since the conversation started. Read from their state:
/// no agent is asked.
fn news(core: &Core, project: &ProjectId, talk: &ProjectConversation) -> Vec<TaskNews> {
    let Some(since) = talk.started_at else {
        return Vec::new();
    };
    let board = core.board();
    let mut news: Vec<TaskNews> = board
        .of_project(project)
        .filter_map(|(id, record)| {
            let column = board.kanban_column(id, |e| core.exec_status(e))?;
            let told = matches!(
                column,
                KanbanColumn::WaitingAnswer
                    | KanbanColumn::ToReview
                    | KanbanColumn::Done
                    | KanbanColumn::Failed
            );
            let run = record.executions.last().filter(|_| told)?;
            let at = core.read_exec(&run.execution, |st| st.updated_at)??;
            (at > since).then(|| TaskNews {
                task: id.clone(),
                title: record.title.clone(),
                column,
                at,
            })
        })
        .collect();
    news.sort_by_key(|n| n.at);
    let old = news.len().saturating_sub(MAX_NEWS);
    news.drain(..old);
    news
}

async fn read(
    State(state): State<AppState>,
    Path(project): Path<String>,
) -> ApiResult<Json<ConversationView>> {
    super::thread::journal_read(move || {
        let (core, project) = (&state.core, project_id(project));
        core.project(&project)?;
        let conversation = load(core, &project)?;
        Ok(Json(ConversationView {
            news: news(core, &project, &conversation),
            conversation,
        }))
    })
    .await
}

/// A harness that can work now, else the first one there is.
fn any_harness(core: &Core) -> Option<HarnessKind> {
    let kinds = core.accounts.harnesses().kinds();
    let usable = kinds.iter().find(|k| core.unusable(**k).is_none());
    usable.or(kinds.first()).copied()
}

/// Opens the conversation, or gives the one that is there. Nothing runs before a message.
async fn start(
    State(state): State<AppState>,
    Path(project): Path<String>,
) -> ApiResult<Json<ConversationView>> {
    let (core, project) = (&state.core, project_id(project));
    core.project(&project)?;
    let conversation = change(core, &project, |talk| {
        if talk.chat.is_none() {
            let opened = chats::open(core, &project, CreateBody::default());
            let (id, record) = match opened {
                Err(e) if e.code == "harness_required" => {
                    let mut body = CreateBody::default();
                    body.harness = any_harness(core);
                    chats::open(core, &project, body)?
                }
                opened => opened?,
            };
            talk.chat = Some(id);
            talk.started_at = Some(record.created_at);
        }
        Ok(talk.clone())
    })?;
    Ok(Json(ConversationView {
        conversation,
        news: Vec::new(),
    }))
}

/// Starts over: the next message opens another one. The old one stays among the chats.
async fn forget(
    State(state): State<AppState>,
    Path(project): Path<String>,
) -> ApiResult<StatusCode> {
    let (core, project) = (&state.core, project_id(project));
    core.project(&project)?;
    let old = change(core, &project, |talk| Ok(std::mem::take(talk).chat))?;
    if let Some(chat) = old {
        // Nobody would read the end of its answer. Not at work: nothing to stop.
        let _ = core.engine.stop_chat_turn(&chat);
    }
    Ok(StatusCode::NO_CONTENT)
}

fn set_state(
    core: &Core,
    project: &ProjectId,
    id: &str,
    from: Option<&CardState>,
    to: CardState,
) -> ApiResult<CardAction> {
    change(core, project, |talk| {
        let card = talk.cards.iter_mut().find(|c| c.id == id);
        let card =
            card.ok_or_else(|| ApiError::not_found("unknown_card", format!("no card {id}")))?;
        if from.is_some_and(|from| card.state != *from) {
            return Err(ApiError::conflict(
                "card_answered",
                "this card is already answered",
            ));
        }
        card.state = to;
        Ok(card.action.clone())
    })
}

#[derive(Deserialize, Default)]
struct AcceptBody {
    /// Launch the new task with this at once. Absent: it waits in `To do`.
    #[serde(default)]
    launch: Option<String>,
}

/// Does what the card says. `launched` is `false` with the reason when the task was created but
/// could not start.
async fn accept(
    State(state): State<AppState>,
    Path((project, id)): Path<(String, String)>,
    ApiJson(body): ApiJson<AcceptBody>,
) -> ApiResult<Json<Value>> {
    let (core, project) = (&state.core, project_id(project));
    core.project(&project)?;
    if let Some(orchestration) = &body.launch {
        super::resolve_launch(core, &project, orchestration)?;
    }
    // Answered first: two clicks never do it twice.
    let action = set_state(
        core,
        &project,
        &id,
        Some(&CardState::Waiting),
        CardState::Dismissed,
    )?;
    let done = match action {
        CardAction::NewTask {
            title,
            description,
            success_criteria,
        } => core.create_task(NewTask {
            title,
            projects: vec![project.clone()],
            groups: Vec::new(),
            description,
            success_criteria,
            ticket_url: None,
        }),
        CardAction::Message { task, text, .. } => say(core, &task, text).await.map(|()| task),
    };
    let task = match done {
        Ok(task) => task,
        Err(e) => {
            set_state(core, &project, &id, None, CardState::Waiting)?;
            return Err(e);
        }
    };
    let accepted = CardState::Accepted {
        done_in: task.clone(),
    };
    set_state(core, &project, &id, None, accepted)?;
    if let Some(orchestration) = &body.launch
        && let Err(e) = launch_repeat(core, &project, &task, orchestration).await
    {
        let why = json!({ "code": e.code, "message": e.message });
        return Ok(Json(json!({ "task": task, "launch_error": why })));
    }
    Ok(Json(json!({ "task": task })))
}

/// Gives the text to the agent of the task. Nobody worked on it yet: it waits for the launch.
async fn say(core: &Arc<Core>, task: &TaskId, text: String) -> ApiResult<()> {
    let board = core.board();
    let record = board.tasks.get(task);
    let record = record.ok_or_else(|| super::tasks::unknown_task(task))?;
    match write_about_pull(core, record, text.clone()).await {
        Err(e) if e.code == "nobody_to_write_to" => {}
        sent => return sent,
    }
    let (core, task) = (Arc::clone(core), task.clone());
    let added = tokio::task::spawn_blocking(move || {
        let runtime = core.task(&task)?;
        let _gate = runtime.gate.blocking_lock();
        points::settle(&core, &task)?;
        points::add_one(&core, &task, text, false, None, None).map(|_| ())
    });
    added.await.map_err(ApiError::internal)?
}

async fn dismiss(
    State(state): State<AppState>,
    Path((project, id)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let (core, project) = (&state.core, project_id(project));
    core.project(&project)?;
    let waiting = CardState::Waiting;
    set_state(core, &project, &id, Some(&waiting), CardState::Dismissed)?;
    Ok(StatusCode::NO_CONTENT)
}
