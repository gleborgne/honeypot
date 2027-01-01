//! The closed list of what a phone can call. Anything else is a file of the page, or nothing.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::extract::ws::WebSocketUpgrade;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::middleware::from_fn_with_state;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use honeypot_i18n::texts_under;
use serde_json::Value;
use tokio::sync::watch;

use crate::caller::{Body, Caller, Keyed, Names, bytes_of, parsed};
use crate::connections::Place;
use crate::dto::{
    AccountRow, AnswerBody, AnswersBody, BranchesView, CloseBody, CompareView, ControlBody,
    DeleteTaskBody, DeletedView, DeletionView, DiffView, DocumentView, ExplainedView, MadeView,
    MessageBody, NewAgentBody, NewChatBody, NewTaskBody, NewTaskChoices, PinBody,
    QuestionAnswerBody, ReactBody, RunnerChoice, SeenView, SnoozeBody, StartBody, StoryView,
    UndoSeenBody,
};
use crate::gateway::Gateway;
use crate::guard::{EVENTS, Lang, PROTOCOL, guard, paired};
use crate::refusal::{Answer, Refusal};
use crate::views::{
    accounts, agents, board, chat, deletion, document, new_agent, new_task, request, shelf, story,
    task, thread, visit,
};
use crate::{entry, images, live, page, theme_css};
use honeypot_gate::Door;

/// A write without pictures.
const SMALL: usize = 64 * 1024;
/// Four pictures of 5 MB in base64, and the words.
const WITH_IMAGES: usize = 28 * 1024 * 1024;
/// The phone says nothing on the live connection.
const HEARD: usize = 1024;

/// What the routes of one door share.
#[derive(Clone)]
pub(crate) struct Phone {
    pub gateway: Gateway,
    pub door: Arc<Door>,
    /// True once the door closes.
    pub closing: watch::Receiver<bool>,
}

pub(crate) fn router(phone: Phone) -> Router {
    let with_images = Router::new()
        .route("/api/tasks", post(create_task))
        .route("/api/tasks/{id}/messages", post(write_to_task))
        .route(
            "/api/tasks/{id}/agents/{execution}/{agent}/messages",
            post(write_to_agent),
        )
        .route("/api/chats", post(create_chat))
        .route("/api/chats/{id}/messages", post(write_to_chat))
        .route("/api/requests/{id}/answer", post(answer_request))
        .merge(crate::point_routes::with_pictures())
        .merge(crate::conversation_routes::with_pictures())
        .layer(DefaultBodyLimit::max(WITH_IMAGES));
    let private = Router::new()
        .route(
            "/api/tasks/{id}/request-steps/{execution}/{agent}/{seq}",
            get(read_request_step),
        )
        .route("/api/session", get(entry::session))
        .route("/api/unpair", post(entry::unpair))
        .route("/api/board", get(read_board))
        .route("/api/attention", get(read_attention))
        .route("/api/requests/{id}", get(read_request))
        .route("/api/requests/{id}/diff", get(read_request_diff))
        .route("/api/tasks/{id}", get(read_task))
        .route("/api/tasks/{id}/thread", get(read_thread))
        .route(
            "/api/tasks/{id}/agents/{execution}/{agent}",
            get(read_agent),
        )
        .route("/api/tasks/{id}/branches", get(read_branches))
        .route("/api/tasks/{id}/documents/{name}", get(read_document))
        .route(
            "/api/tasks/{id}/documents/{name}/versions/{version}",
            get(read_version),
        )
        .route(
            "/api/tasks/{id}/documents/{name}/compare/{version}",
            get(compare_version),
        )
        .route(
            "/api/tasks/{id}/documents/{name}/explain/{version}",
            post(explain_version),
        )
        .route(
            "/api/tasks/{id}/documents/{name}/read/{version}",
            post(document_read),
        )
        .route(
            "/api/tasks/{id}/documents/{name}/questions/{question}/answer",
            post(answer_question),
        )
        .route("/api/tasks/{id}/answers", post(send_answers))
        .route("/api/tasks/{id}/documents/{name}/react", post(react))
        .route("/api/tasks/{id}/reactions/undo", post(undo_reaction))
        .route("/api/story", post(story))
        .route("/api/tasks/{id}/diff", get(read_diff))
        .route("/api/tasks/{id}/runners", get(read_runners))
        .route("/api/tasks/{id}/control", post(control_task))
        .route("/api/tasks/{id}/snooze", post(snooze_task))
        .route("/api/tasks/{id}/pin", post(pin_task))
        .route("/api/tasks/{id}/reopen", post(reopen_task))
        .route("/api/tasks/{id}/close", post(close_task))
        .route("/api/tasks/{id}/deletion", get(read_deletion))
        .route("/api/tasks/{id}/delete", post(delete_task))
        .route("/api/tasks/{id}/start", post(start_task))
        .route("/api/tasks/{id}/agents", post(add_agent))
        .route("/api/tasks/{id}/summary-seen/{at}", post(summary_seen))
        .route("/api/tasks/{id}/opened", post(task_opened))
        .route("/api/visit/present", post(present))
        .route("/api/visit/seen", post(all_seen))
        .route("/api/visit/undo", post(undo_seen))
        .route("/api/alerts/{id}/hide", post(hide_alert))
        .route("/api/new-task", get(new_task_choices))
        .route("/api/accounts", get(read_accounts))
        .route("/api/chats/{id}", get(read_chat))
        .route("/api/chats/{id}/stop", post(stop_chat))
        .route(
            "/api/chats/{id}/requests/{request}/answer",
            post(answer_chat),
        )
        .route("/api/images/task/{id}/{file}", get(images::of_task))
        .route("/api/images/document/{id}/{file}", get(images::of_document))
        .route("/api/images/execution/{id}/{file}", get(images::of_run))
        .route("/api/images/chat/{id}/{file}", get(images::of_chat))
        .route(EVENTS, get(events))
        .layer(DefaultBodyLimit::max(SMALL))
        .merge(with_images)
        .merge(crate::point_routes::routes().layer(DefaultBodyLimit::max(SMALL)))
        .merge(crate::conversation_routes::routes().layer(DefaultBodyLimit::max(SMALL)))
        .merge(crate::review_routes::routes().layer(DefaultBodyLimit::max(SMALL)))
        .merge(crate::agent_review_routes::routes().layer(DefaultBodyLimit::max(SMALL)))
        .merge(crate::logbook_routes::routes().layer(DefaultBodyLimit::max(SMALL)))
        .merge(crate::ticket_routes::routes())
        .merge(crate::try_routes::routes().layer(DefaultBodyLimit::max(SMALL)))
        .merge(crate::planning_routes::routes().layer(DefaultBodyLimit::max(SMALL)))
        .merge(crate::push_routes::routes().layer(DefaultBodyLimit::max(SMALL)))
        .merge(crate::project_routes::routes().layer(DefaultBodyLimit::max(SMALL)))
        .merge(crate::team_routes::routes().layer(DefaultBodyLimit::max(SMALL)))
        .route_layer(from_fn_with_state(phone.clone(), paired));
    let routes = Router::new()
        .route("/theme.css", get(theme))
        .route("/api/strings", get(strings))
        .route(
            "/api/pair",
            post(entry::pair).layer(DefaultBodyLimit::max(SMALL)),
        )
        .merge(private)
        .fallback(page::serve)
        .method_not_allowed_fallback(|| async { Refusal::not_found() })
        .with_state(phone.clone());
    // As a fallback, so that the guard also sees what matches no route.
    Router::new()
        .fallback_service(routes)
        .layer(from_fn_with_state(phone, guard))
}

async fn theme() -> Response {
    let headers = [
        (CONTENT_TYPE, "text/css; charset=utf-8"),
        (CACHE_CONTROL, "no-cache"),
    ];
    (headers, theme_css::css()).into_response()
}

async fn strings(Extension(lang): Extension<Lang>) -> Json<BTreeMap<String, String>> {
    Json(texts_under(lang.0, "mobile"))
}

#[derive(serde::Deserialize)]
struct Subscription {
    task: Option<String>,
}

async fn events(
    axum::extract::Query(subscription): axum::extract::Query<Subscription>,
    State(phone): State<Phone>,
    caller: Caller,
    place: Option<Extension<Arc<Place>>>,
    upgrade: Result<WebSocketUpgrade, axum::extract::ws::rejection::WebSocketUpgradeRejection>,
) -> Answer<Response> {
    let upgrade = upgrade.map_err(|_| Refusal::bad_request())?;
    Ok(upgrade
        .max_message_size(HEARD)
        .max_frame_size(HEARD)
        .protocols([PROTOCOL])
        .on_upgrade(async move |socket| {
            live::stream(
                socket,
                phone.gateway,
                caller.device.id,
                subscription.task,
                phone.closing,
            )
            .await;
            drop(place);
        }))
}

// ---------------------------------------------------------------- reading

async fn read_attention(caller: Caller) -> Answer<Json<board::Attention>> {
    caller.ask(board::attention).await.map(Json)
}

/// Compute a validator from the exact authorized, localized representation.
/// A cache hit still passes through pairing, authorization and view construction.
fn versioned(headers: axum::http::HeaderMap, view: &impl serde::Serialize) -> Answer<Response> {
    use axum::http::header::{ETAG, IF_NONE_MATCH};
    use sha2::{Digest, Sha256};
    let bytes = serde_json::to_vec(view).map_err(|e| Refusal::internal(&e))?;
    let tag = format!("\"{:x}\"", Sha256::digest(&bytes));
    if headers
        .get(IF_NONE_MATCH)
        .is_some_and(|known| known.as_bytes() == tag.as_bytes())
    {
        return Ok((StatusCode::NOT_MODIFIED, [(ETAG, tag)]).into_response());
    }
    Ok((
        [(CONTENT_TYPE, "application/json"), (ETAG, tag.as_str())],
        bytes,
    )
        .into_response())
}

#[derive(serde::Deserialize)]
struct Only {
    project: Option<String>,
}

async fn read_board(
    axum::extract::Query(only): axum::extract::Query<Only>,
    headers: axum::http::HeaderMap,
    caller: Caller,
) -> Answer<Response> {
    let project = only.project.map(|id| id.as_str().into());
    let view = (caller.ask(move |pc| board::view(pc, project.as_ref()))).await?;
    versioned(headers, &view)
}

async fn read_request(
    headers: axum::http::HeaderMap,
    caller: Caller,
    Names([id]): Names<1>,
) -> Answer<Response> {
    let id = id.as_str().into();
    let view = caller.ask(move |pc| request::view(pc, &id)).await?;
    versioned(headers, &view)
}

async fn read_request_diff(caller: Caller, Names([id]): Names<1>) -> Answer<Json<DiffView>> {
    let id = id.as_str().into();
    caller.ask(move |pc| request::diff(pc, &id)).await.map(Json)
}

async fn read_task(
    headers: axum::http::HeaderMap,
    caller: Caller,
    Names([id]): Names<1>,
) -> Answer<Response> {
    let id = id.as_str().into();
    let view = caller.ask(move |pc| task::view(pc, &id)).await?;
    versioned(headers, &view)
}

async fn read_thread(
    headers: axum::http::HeaderMap,
    caller: Caller,
    Names([id]): Names<1>,
) -> Answer<Response> {
    let id = id.as_str().into();
    let view = caller.ask(move |pc| thread::view(pc, &id)).await?;
    versioned(headers, &view)
}

async fn read_request_step(
    caller: Caller,
    Names([id, execution, agent, seq]): Names<4>,
) -> Answer<Json<crate::dto::RequestStepView>> {
    let (id, agent) = (id.as_str().into(), agents::named(&execution, agent));
    let seq = seq
        .parse()
        .map_err(|_| crate::refusal::Refusal::not_found())?;
    caller
        .ask(move |pc| {
            let evidence = pc
                .request_step(&id, &agent, seq)?
                .into_iter()
                .map(honeypot_view::thread::request_standing::evidence_words)
                .map(|(label, text)| (label, crate::paths::without_folders(&text)))
                .collect();
            Ok(Json(crate::dto::RequestStepView { evidence }))
        })
        .await
}

#[derive(serde::Deserialize)]
struct AgentWindow {
    #[serde(default)]
    full: bool,
}

async fn read_agent(
    headers: axum::http::HeaderMap,
    caller: Caller,
    Names([id, execution, agent]): Names<3>,
    axum::extract::Query(window): axum::extract::Query<AgentWindow>,
) -> Answer<Response> {
    let start = std::time::Instant::now();
    let (id, agent) = (id.as_str().into(), agents::named(&execution, agent));
    let (view, timing) = caller
        .ask(move |pc| agents::view(pc, &id, &agent, window.full))
        .await?;
    let mut response = versioned(headers, &view)?;
    let timing = format!(
        "{timing}, gateway;dur={:.2}",
        start.elapsed().as_secs_f64() * 1000.
    );
    if let Ok(value) = timing.parse() {
        response.headers_mut().insert("server-timing", value);
    }
    Ok(response)
}

async fn read_branches(caller: Caller, Names([id]): Names<1>) -> Answer<Json<BranchesView>> {
    let id = id.as_str().into();
    (caller.ask(move |pc| task::branches(pc, &id)).await).map(Json)
}

async fn read_document(caller: Caller, Names([id, name]): Names<2>) -> Answer<Json<DocumentView>> {
    let id = id.as_str().into();
    (caller
        .ask(move |pc| document::view(pc, &id, &name, None))
        .await)
        .map(Json)
}

/// The number of a version, as the address writes it.
fn version_of(written: &str) -> Answer<u32> {
    written.parse().map_err(|_| Refusal::not_found())
}

async fn read_version(
    caller: Caller,
    Names([id, name, version]): Names<3>,
) -> Answer<Json<DocumentView>> {
    let (id, version) = (id.as_str().into(), version_of(&version)?);
    let view = caller.ask(move |pc| document::view(pc, &id, &name, Some(version)));
    view.await.map(Json)
}

async fn compare_version(
    caller: Caller,
    Names([id, name, version]): Names<3>,
) -> Answer<Json<CompareView>> {
    let (id, version) = (id.as_str().into(), version_of(&version)?);
    let view = caller.ask(move |pc| document::compared(pc, &id, &name, version));
    view.await.map(Json)
}

async fn read_diff(caller: Caller, Names([id]): Names<1>) -> Answer<Json<DiffView>> {
    let id = id.as_str().into();
    caller.ask(move |pc| task::diff(pc, &id)).await.map(Json)
}

async fn read_runners(caller: Caller, Names([id]): Names<1>) -> Answer<Json<Vec<RunnerChoice>>> {
    let id = id.as_str().into();
    let runners = caller.ask(move |pc| new_task::runners_of(pc, &id)).await?;
    Ok(Json(runners))
}

async fn new_task_choices(caller: Caller) -> Answer<Json<NewTaskChoices>> {
    caller.ask(new_task::choices).await.map(Json)
}

async fn read_accounts(caller: Caller) -> Answer<Json<Vec<AccountRow>>> {
    caller.ask(accounts::list).await.map(Json)
}

async fn read_chat(
    caller: Caller,
    Names([id]): Names<1>,
    axum::extract::Query(window): axum::extract::Query<chat::Window>,
) -> Answer<Json<chat::Page>> {
    let id = id.as_str().into();
    caller
        .ask(move |pc| chat::view(pc, &id, window))
        .await
        .map(Json)
}

// ---------------------------------------------------------------- writing

async fn answer_request(
    State(phone): State<Phone>,
    caller: Caller,
    Names([id]): Names<1>,
    request: Request,
) -> Answer<StatusCode> {
    let bytes = bytes_of(request, &phone).await?;
    let body: AnswerBody = parsed(&bytes)?;
    let without_pictures = body.images.as_ref().is_none_or(Vec::is_empty);
    if (without_pictures && bytes.len() > SMALL)
        || body.text.as_ref().map_or(0, String::len) + body.seen.as_ref().map_or(0, String::len)
            > SMALL
    {
        return Err(Refusal::too_large());
    }
    let id = id.as_str().into();
    caller.act(move |pc| request::answer(pc, &id, body)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn answer_question(
    caller: Caller,
    Names([id, name, question]): Names<3>,
    Body(body): Body<QuestionAnswerBody>,
) -> Answer<StatusCode> {
    let id = id.as_str().into();
    caller
        .act(move |pc| document::answer(pc, &id, &name, &question, body))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn send_answers(
    caller: Caller,
    Names([id]): Names<1>,
    Body(body): Body<AnswersBody>,
) -> Answer<StatusCode> {
    let id = id.as_str().into();
    caller
        .act(move |pc| document::answer_all(pc, &id, body))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn explain_version(
    caller: Caller,
    Names([id, name, version]): Names<3>,
    Body(_): Body<Value>,
) -> Answer<Json<ExplainedView>> {
    let (id, version) = (id.as_str().into(), version_of(&version)?);
    let said = caller.act(move |pc| document::explained(pc, &id, &name, version));
    said.await.map(Json)
}

async fn document_read(
    caller: Caller,
    Names([id, name, version]): Names<3>,
    Body(_): Body<Value>,
) -> Answer<StatusCode> {
    let (id, version) = (id.as_str().into(), version_of(&version)?);
    caller
        .act(move |pc| document::read(pc, &id, &name, version))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn react(
    caller: Caller,
    Names([id, name]): Names<2>,
    Keyed { body, print }: Keyed<ReactBody>,
) -> Answer<Json<Value>> {
    let (what, key) = (format!("react {id} {name}"), body.key.clone());
    let id = id.as_str().into();
    caller
        .act_once(&what, &print, &key, move |pc| {
            document::react(pc, &id, &name, &body)
        })
        .await
        .map(Json)
}

async fn undo_reaction(
    caller: Caller,
    Names([id]): Names<1>,
    Body(body): Body<MadeView>,
) -> Answer<StatusCode> {
    let id = id.as_str().into();
    caller.act(move |pc| document::undo(pc, &id, body)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn story(caller: Caller, Body(_): Body<Value>) -> Answer<Json<StoryView>> {
    caller.act(story::tell).await.map(Json)
}

async fn control_task(
    caller: Caller,
    Names([id]): Names<1>,
    Body(body): Body<ControlBody>,
) -> Answer<StatusCode> {
    let id = id.as_str().into();
    (caller.act(move |pc| task::control(pc, &id, &body))).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn snooze_task(
    caller: Caller,
    Names([id]): Names<1>,
    Body(body): Body<SnoozeBody>,
) -> Answer<StatusCode> {
    let id = id.as_str().into();
    (caller.act(move |pc| shelf::snooze(pc, &id, &body))).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn pin_task(
    caller: Caller,
    Names([id]): Names<1>,
    Body(body): Body<PinBody>,
) -> Answer<StatusCode> {
    let id = id.as_str().into();
    caller.act(move |pc| shelf::pin(pc, &id, &body)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn reopen_task(
    caller: Caller,
    Names([id]): Names<1>,
    Body(_): Body<Value>,
) -> Answer<StatusCode> {
    let id = id.as_str().into();
    caller.act(move |pc| shelf::reopen(pc, &id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn close_task(
    caller: Caller,
    Names([id]): Names<1>,
    Body(body): Body<CloseBody>,
) -> Answer<StatusCode> {
    let id = id.as_str().into();
    caller.act(move |pc| shelf::close(pc, &id, &body)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Apart from the task: git looks for the work that would be lost.
async fn read_deletion(caller: Caller, Names([id]): Names<1>) -> Answer<Json<DeletionView>> {
    let id = id.as_str().into();
    (caller.ask(move |pc| deletion::view(pc, &id)).await).map(Json)
}

async fn delete_task(
    caller: Caller,
    Names([id]): Names<1>,
    Body(body): Body<DeleteTaskBody>,
) -> Answer<Json<DeletedView>> {
    let id = id.as_str().into();
    (caller.act(move |pc| deletion::delete(pc, &id, &body)).await).map(Json)
}

async fn present(caller: Caller, Body(_): Body<Value>) -> Answer<StatusCode> {
    caller.act(visit::present).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn all_seen(caller: Caller, Body(_): Body<Value>) -> Answer<Json<SeenView>> {
    caller.act(visit::seen).await.map(Json)
}

async fn undo_seen(caller: Caller, Body(body): Body<UndoSeenBody>) -> Answer<StatusCode> {
    caller.act(move |pc| visit::undo(pc, &body)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn summary_seen(
    caller: Caller,
    Names([id, at]): Names<2>,
    Body(_): Body<Value>,
) -> Answer<StatusCode> {
    let id = id.as_str().into();
    let mark = at
        .parse::<jiff::Timestamp>()
        .map_err(|_| crate::refusal::Refusal::bad_request())?;
    caller
        .act(move |pc| Ok(pc.summary_seen(&id, mark)?))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn task_opened(
    caller: Caller,
    Names([id]): Names<1>,
    Body(_): Body<Value>,
) -> Answer<StatusCode> {
    let id = id.as_str().into();
    caller.act(move |pc| visit::opened(pc, &id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn hide_alert(
    caller: Caller,
    Names([id]): Names<1>,
    Body(_): Body<Value>,
) -> Answer<StatusCode> {
    let id = id.as_str().into();
    caller.act(move |pc| visit::hide_alert(pc, &id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn start_task(
    caller: Caller,
    Names([id]): Names<1>,
    Keyed { body, print }: Keyed<StartBody>,
) -> Answer<StatusCode> {
    let what = format!("start {id}");
    let id = id.as_str().into();
    let key = body.key.clone();
    caller
        .act_once(&what, &print, &key, move |pc| {
            new_task::start(pc, &id, &body)
        })
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn add_agent(
    caller: Caller,
    Names([id]): Names<1>,
    Keyed { body, print }: Keyed<NewAgentBody>,
) -> Answer<Json<Value>> {
    let what = format!("agent of {id}");
    let (id, key) = (id.as_str().into(), body.key.clone());
    caller
        .act_once(&what, &print, &key, move |pc| {
            new_agent::open(pc, &id, body)
        })
        .await
        .map(Json)
}

async fn create_task(
    caller: Caller,
    Keyed { body, print }: Keyed<NewTaskBody>,
) -> Answer<Json<Value>> {
    let key = body.key.clone();
    caller
        .act_once("new task", &print, &key, move |pc| {
            new_task::create(pc, body)
        })
        .await
        .map(Json)
}

async fn write_to_task(
    caller: Caller,
    Names([id]): Names<1>,
    Keyed { body, print }: Keyed<MessageBody>,
) -> Answer<StatusCode> {
    let (what, key) = (format!("task {id}"), body.key.clone());
    let id = id.as_str().into();
    caller
        .act_once(&what, &print, &key, move |pc| thread::write(pc, &id, body))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn write_to_agent(
    caller: Caller,
    Names([id, execution, agent]): Names<3>,
    Keyed { body, print }: Keyed<MessageBody>,
) -> Answer<StatusCode> {
    let what = format!("agent {id} {execution} {agent}");
    let key = body.key.clone();
    let (id, agent) = (id.as_str().into(), agents::named(&execution, agent));
    caller
        .act_once(&what, &print, &key, move |pc| {
            agents::write(pc, &id, &agent, body)
        })
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn create_chat(
    caller: Caller,
    Keyed { body, print }: Keyed<NewChatBody>,
) -> Answer<Json<Value>> {
    let key = body.message.key.clone();
    caller
        .act_once("new chat", &print, &key, move |pc| chat::create(pc, body))
        .await
        .map(Json)
}

async fn write_to_chat(
    caller: Caller,
    Names([id]): Names<1>,
    Keyed { body, print }: Keyed<MessageBody>,
) -> Answer<StatusCode> {
    let (what, key) = (format!("chat {id}"), body.key.clone());
    let id = id.as_str().into();
    caller
        .act_once(&what, &print, &key, move |pc| chat::write(pc, &id, body))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn answer_chat(
    caller: Caller,
    Names([id, request]): Names<2>,
    Body(body): Body<AnswerBody>,
) -> Answer<StatusCode> {
    let (id, request) = (id.as_str().into(), request.as_str().into());
    caller
        .act(move |pc| chat::answer(pc, &id, &request, body))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn stop_chat(
    caller: Caller,
    Names([id]): Names<1>,
    Body(_): Body<Value>,
) -> Answer<StatusCode> {
    let id = id.as_str().into();
    caller.act(move |pc| chat::stop(pc, &id)).await?;
    Ok(StatusCode::NO_CONTENT)
}
