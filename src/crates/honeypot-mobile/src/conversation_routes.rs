//! The routes of what the human does with a conversation besides writing to it, part of the closed
//! list of `routes.rs` and behind the same door. An agent of a task and a chat take the same calls.

use axum::Json;
use axum::Router;
use axum::http::StatusCode;
use axum::routing::{get, post};
use serde_json::Value;

use crate::caller::{Body, Caller, Keyed, Names};
use crate::dto::{
    CloseBody, Created, CreditBody, EditMessageBody, EngineBody, EngineView, NameBody,
    RequestEditBody, RequestEditView,
};
use crate::refusal::Answer;
use crate::routes::Phone;
use crate::views::conversation::{self, Talk};
use crate::views::{agents, chat, credit, proposal, request_edit};

pub(crate) fn routes() -> Router<Phone> {
    let agent = "/api/tasks/{id}/agents/{execution}/{agent}";
    let of_agent = |what: &str| format!("{agent}/{what}");
    Router::new()
        .route(&of_agent("engine"), get(read_engine).post(set_engine))
        .route(&of_agent("name"), post(rename))
        .route(&of_agent("stop"), post(stop))
        .route(&of_agent("messages/{message}/edit"), post(edit))
        .route(&of_agent("messages/{message}/remove"), post(remove))
        .route(&of_agent("messages/{message}/now"), post(send_now))
        .route("/api/tasks/{id}/credit", post(task_credit))
        .route("/api/proposals/{id}/accept", post(accept))
        .route("/api/proposals/{id}/dismiss", post(dismiss))
        .route(
            "/api/chats/{id}/engine",
            get(read_chat_engine).post(set_chat_engine),
        )
        .route("/api/chats/{id}/credit", post(chat_credit))
        .route("/api/chats/{id}/afresh", post(afresh))
        .route("/api/chats/{id}/delete", post(delete_chat))
        .route("/api/chats/{id}/messages/{message}/edit", post(edit_chat))
        .route(
            "/api/chats/{id}/messages/{message}/remove",
            post(remove_chat),
        )
        .route("/api/chats/{id}/messages/{message}/now", post(chat_now))
}

/// The pictures added to a request.
pub(crate) fn with_pictures() -> Router<Phone> {
    Router::new().route("/api/tasks/{id}/request", get(read_request).post(save))
}

fn of_agent([id, execution, agent]: [String; 3]) -> Talk {
    Talk::Agent(id.as_str().into(), agents::named(&execution, agent))
}

fn of_message([id, execution, agent, message]: [String; 4]) -> (Talk, String) {
    (of_agent([id, execution, agent]), message)
}

fn of_chat(id: &str) -> Talk {
    Talk::Chat(id.into())
}

async fn done(
    caller: Caller,
    work: impl FnOnce(&crate::caller::Pc<'_>) -> Answer<()> + Send + 'static,
) -> Answer<StatusCode> {
    caller.act(work).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn read_engine(caller: Caller, Names(names): Names<3>) -> Answer<Json<EngineView>> {
    let talk = of_agent(names);
    let view = caller.ask(move |pc| conversation::engine(pc, &talk));
    view.await.map(Json)
}

async fn read_chat_engine(caller: Caller, Names([id]): Names<1>) -> Answer<Json<EngineView>> {
    let talk = of_chat(&id);
    let view = caller.ask(move |pc| conversation::engine(pc, &talk));
    view.await.map(Json)
}

async fn set_engine(
    caller: Caller,
    Names(names): Names<3>,
    Body(body): Body<EngineBody>,
) -> Answer<StatusCode> {
    let talk = of_agent(names);
    done(caller, move |pc| conversation::set_engine(pc, &talk, &body)).await
}

async fn set_chat_engine(
    caller: Caller,
    Names([id]): Names<1>,
    Body(body): Body<EngineBody>,
) -> Answer<StatusCode> {
    let talk = of_chat(&id);
    done(caller, move |pc| conversation::set_engine(pc, &talk, &body)).await
}

async fn rename(
    caller: Caller,
    Names([id, execution, agent]): Names<3>,
    Body(body): Body<NameBody>,
) -> Answer<StatusCode> {
    let (id, agent) = (id.as_str().into(), agents::named(&execution, agent));
    done(caller, move |pc| {
        conversation::rename(pc, &id, &agent, &body.name)
    })
    .await
}

async fn stop(
    caller: Caller,
    Names([id, execution, agent]): Names<3>,
    Body(_): Body<Value>,
) -> Answer<StatusCode> {
    let (id, agent) = (id.as_str().into(), agents::named(&execution, agent));
    done(caller, move |pc| conversation::stop(pc, &id, &agent)).await
}

async fn edit(
    caller: Caller,
    Names(names): Names<4>,
    Body(body): Body<EditMessageBody>,
) -> Answer<StatusCode> {
    let (talk, message) = of_message(names);
    done(caller, move |pc| {
        conversation::edit(pc, &talk, &message, &body.text)
    })
    .await
}

async fn remove(
    caller: Caller,
    Names(names): Names<4>,
    Body(_): Body<Value>,
) -> Answer<StatusCode> {
    let (talk, message) = of_message(names);
    done(caller, move |pc| conversation::remove(pc, &talk, &message)).await
}

async fn send_now(
    caller: Caller,
    Names(names): Names<4>,
    Body(_): Body<Value>,
) -> Answer<StatusCode> {
    let (talk, message) = of_message(names);
    done(caller, move |pc| {
        conversation::send_now(pc, &talk, &message)
    })
    .await
}

async fn edit_chat(
    caller: Caller,
    Names([id, message]): Names<2>,
    Body(body): Body<EditMessageBody>,
) -> Answer<StatusCode> {
    let talk = of_chat(&id);
    done(caller, move |pc| {
        conversation::edit(pc, &talk, &message, &body.text)
    })
    .await
}

async fn remove_chat(
    caller: Caller,
    Names([id, message]): Names<2>,
    Body(_): Body<Value>,
) -> Answer<StatusCode> {
    let talk = of_chat(&id);
    done(caller, move |pc| conversation::remove(pc, &talk, &message)).await
}

async fn chat_now(
    caller: Caller,
    Names([id, message]): Names<2>,
    Body(_): Body<Value>,
) -> Answer<StatusCode> {
    let talk = of_chat(&id);
    done(caller, move |pc| {
        conversation::send_now(pc, &talk, &message)
    })
    .await
}

async fn task_credit(
    caller: Caller,
    Names([id]): Names<1>,
    Body(body): Body<CreditBody>,
) -> Answer<StatusCode> {
    let id = id.as_str().into();
    done(caller, move |pc| credit::go_on(pc, &id, &body)).await
}

async fn chat_credit(
    caller: Caller,
    Names([id]): Names<1>,
    Body(body): Body<CreditBody>,
) -> Answer<StatusCode> {
    let id = id.as_str().into();
    done(caller, move |pc| credit::chat_goes_on(pc, &id, &body)).await
}

async fn accept(
    caller: Caller,
    Names([id]): Names<1>,
    Body(_): Body<Value>,
) -> Answer<Json<Created>> {
    let id = id.as_str().into();
    let made = caller.act(move |pc| proposal::accept(pc, &id));
    made.await.map(Json)
}

async fn dismiss(
    caller: Caller,
    Names([id]): Names<1>,
    Body(_): Body<Value>,
) -> Answer<StatusCode> {
    let id = id.as_str().into();
    done(caller, move |pc| proposal::dismiss(pc, &id)).await
}

async fn afresh(
    caller: Caller,
    Names([id]): Names<1>,
    Body(_): Body<Value>,
) -> Answer<Json<Created>> {
    let id = id.as_str().into();
    let made = caller.act(move |pc| chat::afresh(pc, &id));
    made.await.map(Json)
}

async fn delete_chat(
    caller: Caller,
    Names([id]): Names<1>,
    Body(body): Body<CloseBody>,
) -> Answer<StatusCode> {
    let id = id.as_str().into();
    done(caller, move |pc| chat::delete(pc, &id, &body)).await
}

async fn read_request(caller: Caller, Names([id]): Names<1>) -> Answer<Json<RequestEditView>> {
    let id = id.as_str().into();
    let view = caller.ask(move |pc| request_edit::view(pc, &id));
    view.await.map(Json)
}

async fn save(
    caller: Caller,
    Names([id]): Names<1>,
    Keyed { body, print }: Keyed<RequestEditBody>,
) -> Answer<StatusCode> {
    let (what, key) = (format!("request {id}"), body.key.clone());
    let id = id.as_str().into();
    caller
        .act_once(&what, &print, &key, move |pc| {
            request_edit::save(pc, &id, body)
        })
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
