//! Documents of a task and the notes of its agents (spec §8).
//!
//! The service is the [`DocumentHost`] of the engine: it stores the versions, journals who did
//! what, and enforces who may rewrite a text or change an item. The human goes through the HTTP
//! routes, with the same storage and fewer rules.
//!
//! The human may also edit `documents/<name>.md` with any editor: a file that no longer matches
//! the last version becomes a new version, by the human.

#[cfg(doc)]
use honeypot_engine::DocumentHost;

mod answers;
mod answers_together;
mod asked_twice;
mod discussed;
mod host;
mod passage;
mod questions;
mod reactions;
mod remarks;
mod routes;
mod rules;
mod store;
mod tries;
mod versions;
mod views;

pub(super) use answers::{check_no_answer, take_back};
pub(crate) use answers::{look_all as settle_answers, on_execution_event};
pub(super) use asked_twice::reply;
pub(super) use discussed::{discussed, undiscussed};

use discussed::known_to_ask;
pub(crate) use host::{drop_items_of, install, part, text, versions};
use host::{publish_for_agent, with_documents};
use questions::{QuestionView, checked_questions, question_views, still_open};
pub use routes::{BODY_LIMIT, comment, get, list, notes, put, set_item};
use rules::{
    check_content, check_rewrite, check_status, clean, document, is_live, is_same, item, line_of,
    may_decide, name_of, normalized, refused, stale,
};
use store::{adopt_edits, as_published, same_text, store_version, text_of, unknown_version};
use tries::{checked_tries, same_tries, tries_left};
pub use views::{ActorView, DocumentDetail, DocumentView};
use views::{Names, detail};

use axum::Router;
use axum::routing::{get as reading, post};
use honeypot_core::TaskId;

use crate::AppState;
use crate::core::Core;
use crate::error::ApiResult;

/// What the human does with a document besides writing it.
pub fn reading_routes() -> Router<AppState> {
    Router::new()
        .route("/tasks/{task}/questions", reading(questions::list))
        .route("/tasks/{task}/answers", post(answers_together::post))
        .route("/tasks/{task}/pictures/{file}", reading(routes::picture))
        .nest(
            "/tasks/{task}/documents/{name}",
            Router::new()
                .route("/versions", reading(versions::list))
                .route("/read", post(versions::mark_read))
                .route("/questions/{question}/answer", post(answers::post))
                .route("/reactions", post(reactions::post)),
        )
        .route("/tasks/{task}/reactions/undo", post(reactions::undo))
        .merge(remarks::routes())
        .merge(tries::routes())
}

/// Publishes for `by`, as if it had called the tool.
pub(crate) fn publish_as(
    core: &Core,
    by: &honeypot_engine::DocumentCaller,
    new: impl FnOnce(&honeypot_core::TaskState) -> ApiResult<honeypot_engine::NewDocument>,
) -> ApiResult<honeypot_engine::Published> {
    with_documents(core, &by.task, |runtime, state| {
        publish_for_agent(core, runtime, state, by, new(state)?)
    })
}

/// The text of one version.
pub(super) fn version_text(
    core: &Core,
    task: &TaskId,
    name: &str,
    version: u32,
) -> ApiResult<String> {
    text_of(&*core.task(task)?, name, version)
}

pub(super) fn actor_view(core: &Core, actor: &honeypot_core::Actor) -> ActorView {
    Names::new(core).view(actor)
}

/// The texts of the last version of every document, by name.
pub(crate) fn texts(core: &Core, task: &TaskId) -> ApiResult<Vec<(String, String)>> {
    with_documents(core, task, |runtime, state| {
        let all = state.documents.iter();
        // A version without its text is told by whoever opens it.
        Ok(all
            .filter_map(|(name, d)| Some((name.clone(), text_of(runtime, name, d.version).ok()?)))
            .collect())
    })
}

pub(crate) use store::same_text as is_same_text;
