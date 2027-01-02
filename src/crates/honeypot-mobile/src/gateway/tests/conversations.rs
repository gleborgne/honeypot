//! What a phone does with a conversation besides writing to it, and with what waits around it: a
//! proposal, an account without credit, the request of a task.

use honeypot_client::board::BoardClient;
use honeypot_client::{ConversationRef, OutgoingMessage, ServiceClient};
use honeypot_core::{AgentRef, ExecutionId};

use super::*;

const CHAT: &str = "/api/chats/chat-quotas";

impl Site {
    async fn call(&self, pass: &str, path: String, body: Value) -> Reply {
        self.write(&path, pass, body).await
    }
}

/// An agent of a task that works now, by the address of its page.
async fn at_work(site: &Site) -> (AgentRef, String) {
    for task in site.client.board().expect("board") {
        for run in site.client.task_agents(&task.id).expect("agents") {
            let sessions = site.client.sessions(&run.execution).unwrap_or_default();
            let mut sessions = sessions.into_iter();
            let known = |id: &str| run.agents.iter().any(|agent| agent.id == id);
            let busy = sessions.find(|s| {
                s.live.is_some_and(|live| live.busy)
                    && s.conversation.controls.model
                    && known(&s.agent)
            });
            if let Some(session) = busy {
                let path = format!(
                    "/api/tasks/{}/agents/{}/{}",
                    task.id, run.execution, session.agent
                );
                let agent = AgentRef {
                    execution: run.execution,
                    agent: session.agent,
                };
                return (agent, path);
            }
        }
    }
    panic!("the demo has an agent at work")
}

fn held(text: &str) -> OutgoingMessage {
    OutgoingMessage {
        text: text.into(),
        images: Vec::new(),
        hold: true,
        id: None,
    }
}

fn unread(view: &Value) -> Option<Value> {
    let blocks = view["thread"]["blocks"].as_array().expect("blocks");
    let mine = blocks.iter().rev().find(|b| b["unread"].is_object())?;
    Some(mine["unread"].clone())
}

#[tokio::test]
async fn an_agent_is_set_renamed_and_stopped() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let (_, path) = at_work(&site).await;
    let before = site.read(&path, &pass).await.json();
    assert_eq!(before["session"]["can_stop"], true, "{}", before["session"]);
    assert_eq!(before["session"]["can_change_model"], true);
    assert_ne!(before["session"]["model"], "");

    let engine = site.read(&format!("{path}/engine"), &pass).await.json();
    assert!(engine["models"].as_array().expect("models").len() > 1);
    let set = |body| site.call(&pass, format!("{path}/engine"), body);
    assert_eq!(set(json!({})).await.status, StatusCode::BAD_REQUEST);
    let odd = set(json!({ "model": "gone" })).await;
    assert_eq!(odd.refusal(), refused(409, "state_changed"));
    let model = engine["models"][1]["id"].clone();
    let done = set(json!({ "model": model })).await;
    assert_eq!(done.status, StatusCode::NO_CONTENT);
    assert_eq!(
        set(json!({ "effort": "low" })).await.status,
        StatusCode::NO_CONTENT
    );
    let engine = site.read(&format!("{path}/engine"), &pass).await.json();
    let on = |list: &str| {
        let list = engine[list].as_array().expect("choices").clone();
        list.into_iter().find(|c| c["on"] == true).expect("one")["id"].clone()
    };
    assert_eq!((on("models"), on("efforts")), (model, json!("low")));

    let name = |name| site.call(&pass, format!("{path}/name"), json!({ "name": name }));
    assert_eq!(name("  ").await.refusal(), refused(400, "words_needed"));
    assert_eq!(name("Écrans").await.status, StatusCode::NO_CONTENT);
    let page = site.read(&path, &pass).await.json();
    assert_eq!(page["agent"]["name"], "Écrans");

    // The second one finds it stopped already.
    for _ in 0..2 {
        let stop = site.write(&format!("{path}/stop"), &pass, json!({})).await;
        assert_eq!(stop.status, StatusCode::NO_CONTENT);
    }
    let page = site.read(&path, &pass).await.json();
    assert_eq!(page["session"]["can_stop"], false);
}

#[tokio::test]
async fn a_message_nobody_read_is_changed_sent_now_or_taken_back() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let (agent, path) = at_work(&site).await;
    let write = |text| {
        let sent = (site.client).send_message(&agent.execution, &agent.agent, held(text));
        sent.expect("sent")
    };
    write("Look at the footer");
    let waits = unread(&site.read(&path, &pass).await.json()).expect("it waits");
    assert_eq!(waits["text"], "Look at the footer");
    assert_eq!(waits["can_send_now"], true);
    let message = waits["message"].as_str().expect("an id");
    let call = |message: &str, what: &str, body| {
        let path = format!("{path}/messages/{message}/{what}");
        let site = &site;
        let pass = pass.clone();
        async move { site.write(&path, &pass, body).await }
    };
    let empty = call(message, "edit", json!({ "text": " " })).await;
    assert_eq!(empty.refusal(), refused(400, "words_needed"));
    let edited = call(message, "edit", json!({ "text": "Look at the header" })).await;
    assert_eq!(edited.status, StatusCode::NO_CONTENT);
    let waits = unread(&site.read(&path, &pass).await.json()).expect("it waits");
    assert_eq!(waits["text"], "Look at the header");
    assert_eq!(
        call(message, "now", json!({})).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(unread(&site.read(&path, &pass).await.json()), None);
    let late = call(message, "remove", json!({})).await;
    assert_eq!(late.refusal(), refused(409, "message_delivered"));
}

#[tokio::test]
async fn a_message_of_a_chat_is_taken_back() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let mut all: Vec<Value> = Vec::new();
    let projects = site.read("/api/projects", &pass).await.json();
    for project in projects.as_array().expect("projects") {
        let id = project["id"].as_str().expect("an id");
        let path = format!("/api/projects/{id}/chats");
        let chats = site.read(&path, &pass).await.json();
        let chats = chats.as_array().expect("chats");
        assert!(chats.iter().all(|chat| chat["project_id"] == id));
        all.extend(chats.iter().cloned());
    }
    let busy = all.iter().find(|chat| chat["busy"] == true);
    let busy = busy.expect("a busy one");
    let id = busy["id"].as_str().expect("an id");
    (site.client.send_chat(&id.into(), held("One more thing"))).expect("sent");
    let path = format!("/api/chats/{id}");
    let waits = unread(&site.read(&path, &pass).await.json()).expect("it waits");
    let message = waits["message"].as_str().expect("an id");
    let gone = site.call(
        &pass,
        format!("{path}/messages/{message}/remove"),
        json!({}),
    );
    assert_eq!(gone.await.status, StatusCode::NO_CONTENT);
    assert_eq!(unread(&site.read(&path, &pass).await.json()), None);
}

#[tokio::test]
async fn a_chat_starts_afresh_and_is_deleted() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let engine = format!("{CHAT}/engine");
    let choices = site.read(&engine, &pass).await.json();
    let model = choices["models"][1]["id"].clone();
    let set = site.write(&engine, &pass, json!({ "model": model }));
    assert_eq!(set.await.status, StatusCode::NO_CONTENT);

    let made = site
        .write(&format!("{CHAT}/afresh"), &pass, json!({}))
        .await;
    let new = made.json()["id"].as_str().expect("an id").to_owned();
    assert_ne!(new, "chat-quotas");
    let old = ConversationRef::Chat("chat-quotas".into());
    assert_ne!(old, ConversationRef::Chat(new.as_str().into()));
    let chat = site.client.chat(&new.as_str().into()).expect("the chat");
    assert!(
        !chat
            .entries
            .iter()
            .any(|e| matches!(e.item, honeypot_client::TranscriptItem::HumanMessage { .. }))
    );
    assert_eq!(json!(chat.conversation.settings.model), model);
    // Nothing was said in this one: it is fresh already.
    let again = site.call(&pass, format!("/api/chats/{new}/afresh"), json!({}));
    assert_eq!(again.await.json()["id"], new);

    let delete = format!("{CHAT}/delete");
    let unasked = site.write(&delete, &pass, json!({})).await;
    assert_eq!(unasked.refusal(), refused(409, "confirmation_required"));
    let gone = site
        .write(&delete, &pass, json!({ "confirmed": true }))
        .await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT);
    assert_eq!(site.read(CHAT, &pass).await.status, StatusCode::NOT_FOUND);
}

/// The proposals the conversations of the tasks show, as (task, block).
async fn proposals(site: &Site, pass: &str) -> Vec<Value> {
    let mut found = Vec::new();
    for task in site.client.board().expect("board") {
        let path = format!("/api/tasks/{}/thread", task.id);
        let thread = site.read(&path, pass).await.json();
        let blocks = thread["blocks"].as_array().expect("blocks").clone();
        found.extend(blocks.into_iter().filter(|b| b["type"] == "proposal"));
    }
    found
}

#[tokio::test]
async fn a_proposal_becomes_a_task_or_is_left_aside_once() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let shown = proposals(&site, &pass).await;
    assert!(shown.len() > 1, "{shown:?}");
    assert!(shown.iter().all(|block| block["state"] == "open"));
    let id = |at: usize| shown[at]["proposal"].as_str().expect("an id").to_owned();
    let call = |id: String, what: &'static str| {
        let (site, pass) = (&site, pass.clone());
        async move {
            let path = format!("/api/proposals/{id}/{what}");
            site.write(&path, &pass, json!({})).await
        }
    };
    let made = call(id(0), "accept").await;
    let task = made.json()["id"].as_str().expect("a task").to_owned();
    let view = site.read(&format!("/api/tasks/{task}"), &pass).await.json();
    assert_eq!(view["title"], shown[0]["title"]);
    assert_ne!(call(id(0), "accept").await.status, StatusCode::OK);
    assert_eq!(call(id(1), "dismiss").await.status, StatusCode::NO_CONTENT);
    assert_eq!(proposals(&site, &pass).await.len(), shown.len() - 2);
}

#[tokio::test]
async fn a_task_without_credit_goes_on_with_another_account_or_is_tried_again() {
    for other in [true, false] {
        let site = Site::new();
        let pass = site.phone("Phone").await;
        let path = "/api/tasks/t-docs";
        let credit = site.read(path, &pass).await.json()["credit"].clone();
        assert_eq!(credit["can_retry"], true, "{credit}");
        let quota = credit["quota"].clone();
        let go_on = |body| site.write("/api/tasks/t-docs/credit", &pass, body);
        let moved = go_on(json!({ "quota": "codex" })).await;
        assert_eq!(moved.refusal(), refused(409, "state_changed"));
        let to = match other {
            true => {
                let others = credit["others"].as_array().expect("accounts").clone();
                let ready = others.iter().find(|account| account["ready"] == true);
                ready.expect("one with credit")["quota"].clone()
            }
            false => Value::Null,
        };
        let done = go_on(json!({ "quota": quota, "to": to })).await;
        assert_eq!(done.status, StatusCode::NO_CONTENT, "{to}");
        assert_eq!(site.read(path, &pass).await.json()["credit"], Value::Null);
        let late = go_on(json!({ "quota": quota })).await;
        assert_eq!(late.refusal(), refused(409, "state_changed"));
    }
}

#[tokio::test]
async fn the_request_of_a_task_is_changed_with_its_pictures() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let path = "/api/tasks/t-vague/request";
    let view = site.read(path, &pass).await.json();
    let png = json!({ "name": "a.png", "media_type": "image/png", "data": "iVBORw0KGgoAAAAA" });
    let body = |key: &str, title: &str, seen: &Value, more: Value| {
        let mut body = json!({ "key": key, "title": title, "text": "New words", "seen": seen });
        for (name, value) in more.as_object().expect("fields") {
            body[name] = value.clone();
        }
        body
    };
    let untitled = body("k0", " ", &view["seen"], json!({}));
    let refusal = site.write(path, &pass, untitled).await.refusal();
    assert_eq!(refusal, refused(400, "words_needed"));
    let first = body("k1", "New title", &view["seen"], json!({ "images": [png] }));
    // The same key twice: once.
    for _ in 0..2 {
        let done = site.write(path, &pass, first.clone()).await;
        assert_eq!(done.status, StatusCode::NO_CONTENT);
    }
    let now = site.read(path, &pass).await.json();
    assert_eq!(
        (&now["title"], &now["text"]),
        (&json!("New title"), &json!("New words"))
    );
    let file = now["files"][0]["name"].clone();
    let picture = now["files"][0]["url"].as_str().expect("an address");
    assert_eq!(site.read(picture, &pass).await.status, StatusCode::OK);

    let old = body("k2", "Old", &view["seen"], json!({}));
    let refusal = site.write(path, &pass, old).await.refusal();
    assert_eq!(refusal, refused(409, "request_changed"));
    let kept = now["files"].as_array().expect("files").len();
    let fewer = body(
        "k3",
        "New title",
        &now["seen"],
        json!({ "removed": [file] }),
    );
    assert_eq!(
        site.write(path, &pass, fewer).await.status,
        StatusCode::NO_CONTENT
    );
    let last = site.read(path, &pass).await.json();
    assert_eq!(last["files"].as_array().expect("files").len(), kept - 1);
    assert_eq!(last["text"], "New words");
}

#[tokio::test]
async fn the_projects_of_a_task_are_changed() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let path = "/api/tasks/t-vague/request";
    let view = site.read(path, &pass).await.json();
    let linked = |view: &Value| -> Vec<Value> {
        let all = view["links"].as_array().expect("links").iter();
        let on = all.filter(|link| link["linked"] == true);
        on.map(|link| json!({ "kind": link["kind"], "id": link["id"] }))
            .collect()
    };
    let before = linked(&view);
    let other = (view["links"].as_array().expect("links").iter())
        .find(|link| link["linked"] == false && link["kind"] == "project")
        .expect("another project");
    let other = json!({ "kind": "project", "id": other["id"] });
    let save = |key: &str, links: Value| {
        let body = json!({ "key": key, "title": view["title"], "text": view["text"], "seen": view["seen"], "links": links });
        site.write(path, &pass, body)
    };
    let odd = json!([{ "kind": "project", "id": "p-nobody" }]);
    assert_eq!(save("k1", odd).await.status, StatusCode::BAD_REQUEST);

    // The first one becomes the main project.
    let mut wanted = vec![other.clone()];
    wanted.extend(before);
    let done = save("k2", json!(wanted)).await;
    assert_eq!(done.status, StatusCode::NO_CONTENT);
    let now = site.read(path, &pass).await.json();
    assert_eq!(linked(&now), wanted);
    let task = site.read("/api/tasks/t-vague", &pass).await.json();
    assert_eq!(task["project_id"], other["id"]);

    // Said nothing: they stay. Said none: the task has none.
    assert_eq!(save("k3", Value::Null).await.status, StatusCode::NO_CONTENT);
    let now = site.read(path, &pass).await.json();
    assert_eq!(linked(&now), wanted);
    assert_eq!(save("k4", json!([])).await.status, StatusCode::NO_CONTENT);
    let now = site.read(path, &pass).await.json();
    assert_eq!(linked(&now), Vec::<Value>::new());
}

#[tokio::test]
async fn an_agent_of_another_task_is_out_of_reach() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let (agent, _) = at_work(&site).await;
    let nobody = AgentRef {
        execution: ExecutionId::from("e-nobody"),
        ..agent
    };
    let path = format!(
        "/api/tasks/t-docs/agents/{}/{}",
        nobody.execution, nobody.agent
    );
    for (what, body) in [
        ("stop", json!({})),
        ("name", json!({ "name": "x" })),
        ("engine", json!({ "model": "opus" })),
        ("messages/m/now", json!({})),
    ] {
        let reply = site.write(&format!("{path}/{what}"), &pass, body).await;
        assert_eq!(reply.refusal(), refused(404, "not_found"), "{what}");
    }
}
