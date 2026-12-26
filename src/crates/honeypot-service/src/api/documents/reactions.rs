//! What the human does with a passage of a document: note it for themselves, ask its author,
//! keep it for the review, or follow it as a point.
//!
//! Each reaction answers with what it made, and the same object takes it back while nobody has it.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use honeypot_core::projection::TaskState;
use honeypot_core::{Actor, AgentRef, MessageDelivery, PointPlace, PrivateNote, TaskId};
use honeypot_harness::UserMessage;
use serde::{Deserialize, Serialize};

use super::answers::take_back;
use super::passage::Passage;
use super::{ActorView, Names, clean, document, name_of, unknown_version, with_documents};
use crate::AppState;
use crate::api::afterword::{last_in_charge, write_to};
use crate::api::tasks::unknown_task;
use crate::api::thread::recipient;
use crate::api::{ApiJson, points, private_notes, task_id};
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

const MAX_QUOTE_CHARS: usize = 2000;
const MAX_WORDS_CHARS: usize = 4000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ReactionKind {
    /// For the human only. No agent ever gets it.
    Note,
    Ask,
    /// A point that leaves with the next review.
    Review,
    Point,
}

#[derive(Debug, Deserialize)]
pub struct ReactionBody {
    kind: ReactionKind,
    version: u32,
    quote: String,
    #[serde(default)]
    text: Option<String>,
}

/// What a reaction made.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Made {
    Note {
        id: String,
    },
    Message {
        #[serde(flatten)]
        to: AgentRef,
        id: String,
    },
    Point {
        id: u64,
    },
}

#[derive(Serialize)]
pub struct Reacted {
    made: Made,
    /// `POST /tasks/{t}/reactions/undo` with `made` takes it back. `false`: it already left.
    can_undo: bool,
    /// The number the human reads, for a point.
    #[serde(skip_serializing_if = "Option::is_none")]
    number: Option<u32>,
    /// The agent that gets the question.
    #[serde(skip_serializing_if = "Option::is_none")]
    to: Option<ActorView>,
}

/// `POST /tasks/{t}/documents/{name}/reactions`.
pub async fn post(
    State(state): State<AppState>,
    Path((task, name)): Path<(String, String)>,
    ApiJson(body): ApiJson<ReactionBody>,
) -> ApiResult<(StatusCode, Json<Reacted>)> {
    let core = &state.core;
    let task = task_id(task);
    let words = clean(body.text);
    let quote = body.quote.trim();
    check(body.kind, quote, words.as_deref())?;
    let (name, author) = with_documents(core, &task, |_, state| {
        let name = name_of(&name)?;
        let last = document(state, &name)?.version;
        if !(1..=last).contains(&body.version) {
            return Err(unknown_version(&name, body.version));
        }
        let author = author_of(state, &name, body.version);
        Ok((name, author))
    })?;
    let passage = Passage {
        document: &name,
        version: body.version,
        quote,
    };
    let reacted = match body.kind {
        ReactionKind::Note => {
            let note = PrivateNote {
                id: uuid::Uuid::now_v7().simple().to_string(),
                at: core.now(),
                text: words.unwrap_or_default(),
                document: name.clone(),
                version: body.version,
                quote: quote.to_owned(),
            };
            let made = Made::Note {
                id: note.id.clone(),
            };
            private_notes::add(core, &task, note)?;
            Reacted::new(made, true)
        }
        ReactionKind::Ask => {
            let message = passage.question(&words.unwrap_or_default());
            ask(core, &task, author, message).await?
        }
        ReactionKind::Review | ReactionKind::Point => {
            let place = PointPlace::Document {
                name: name.clone(),
                version: body.version,
                section: None,
                excerpt: quote.to_owned(),
            };
            let text = words.unwrap_or_else(|| quote.to_owned());
            let review = body.kind == ReactionKind::Review;
            add_point(core, &task, text, review, place).await?
        }
    };
    Ok((StatusCode::CREATED, Json(reacted)))
}

impl Reacted {
    fn new(made: Made, can_undo: bool) -> Self {
        Self {
            made,
            can_undo,
            number: None,
            to: None,
        }
    }
}

fn check(kind: ReactionKind, quote: &str, words: Option<&str>) -> ApiResult<()> {
    let invalid = |message: &str| Err(ApiError::invalid("invalid_reaction", message));
    if quote.is_empty() {
        return invalid("select a passage");
    }
    if quote.chars().count() > MAX_QUOTE_CHARS {
        return invalid("the passage is too long");
    }
    match words {
        None if kind == ReactionKind::Ask => invalid("say what you ask"),
        Some(words) if words.chars().count() > MAX_WORDS_CHARS => invalid("the text is too long"),
        _ => Ok(()),
    }
}

/// The agent that wrote this version; for a version of the human, the last one that wrote the
/// document.
fn author_of(state: &TaskState, name: &str, version: u32) -> Option<AgentRef> {
    let record = state.documents.get(name)?;
    let up_to = record
        .versions
        .iter()
        .rev()
        .filter(|v| v.version <= version);
    let mut agents = up_to.filter_map(|v| v.by.agent());
    agents
        .next()
        .or_else(|| record.updated_by.agent())
        .or_else(|| record.author.agent())
        .cloned()
}

/// The question leaves at once: an author that has finished takes its conversation up again.
async fn ask(
    core: &Core,
    task: &TaskId,
    author: Option<AgentRef>,
    message: String,
) -> ApiResult<Reacted> {
    let nobody = || {
        let board = core.board();
        let record = board.tasks.get(task)?;
        recipient(core, record).or_else(|| last_in_charge(core, record))
    };
    let to = author
        .or_else(nobody)
        .ok_or_else(|| ApiError::conflict("nobody_to_write_to", "no agent worked on the task"))?;
    let message = UserMessage::text(message);
    let sent = write_to(core, &to.execution, &to.agent, message, false).await?;
    Ok(Reacted {
        to: Some(Names::new(core).view(&Actor::Agent(to.clone()))),
        ..Reacted::new(
            Made::Message { to, id: sent.id },
            sent.delivery == MessageDelivery::NextTurn,
        )
    })
}

async fn add_point(
    core: &Core,
    task: &TaskId,
    text: String,
    review: bool,
    place: PointPlace,
) -> ApiResult<Reacted> {
    let runtime = core.task(task)?;
    let _gate = runtime.gate.lock().await;
    points::settle(core, task)?;
    let added = points::add_one(core, task, text, review, Some(place), None)?;
    let number = runtime.read(|state| {
        let point = state.record.as_ref().and_then(|r| r.point(added));
        point.map(|p| p.number)
    });
    Ok(Reacted {
        number,
        ..Reacted::new(Made::Point { id: added }, true)
    })
}

/// `POST /tasks/{t}/reactions/undo`, with what the reaction made.
pub async fn undo(
    State(state): State<AppState>,
    Path(task): Path<String>,
    ApiJson(made): ApiJson<Made>,
) -> ApiResult<StatusCode> {
    let core = &state.core;
    let task = task_id(task);
    match made {
        Made::Note { id } => private_notes::remove(core, &task, &id)?,
        Made::Message { to, id } => {
            let board = core.board();
            let record = board.tasks.get(&task).ok_or_else(|| unknown_task(&task))?;
            if record.execution(&to.execution).is_none() {
                return Err(ApiError::not_found(
                    "unknown_execution",
                    format!("no execution {} in task {task}", to.execution),
                ));
            }
            let runtime = core.task(&task)?;
            let _gate = runtime.gate.lock().await;
            if !take_back(core, &to, &id)? {
                return Err(ApiError::conflict(
                    "message_delivered",
                    "the agent already read it",
                ));
            }
        }
        Made::Point { id } => {
            let runtime = core.task(&task)?;
            let _gate = runtime.gate.lock().await;
            points::settle(core, &task)?;
            let board = core.board();
            let record = board.tasks.get(&task).ok_or_else(|| unknown_task(&task))?;
            points::withdraw(core, &task, record, id)?;
        }
    }
    Ok(StatusCode::NO_CONTENT)
}
