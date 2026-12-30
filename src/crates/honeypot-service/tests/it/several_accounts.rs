//! Several accounts of Claude Code through the API: adding, signing in, choosing, removing, and
//! going on under another one. `claude` is the small script of `sign_in.rs`.

use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

use crate::common::{PROJECT, Running, wait_for};
use crate::sign_in::{Claude, refused};

const WORK: &str = "/accounts/claude%2Fwork";
const WORK_SIGN_IN: &str = "/harnesses/claude%2Fwork/sign-in";

/// Nothing is left in the first turn of a session; a session that goes on answers.
const EMPTY_THEN_DONE: &str = r#"
limits: { whole: true, windows: [{ id: week, minutes: 10080, used: 40 }] }
turns:
  - events: [{ type: message, text: Starting. }, { type: quota_exhausted }]
resumed:
  - events: [{ type: message, text: Done. }]
"#;

/// It says its limits: without them, a machine that has no `claude` hides the harness.
const DONE: &str = "
limits: { whole: true, windows: [{ id: week, minutes: 10080, used: 40 }] }
turns:
  - events: [{ type: message, text: Done. }]
";

async fn accounts(service: &Running) -> Vec<Value> {
    let view = service.get("/accounts").await;
    view["harnesses"][0]["accounts"].as_array().unwrap().clone()
}

async fn add(service: &Running, name: &str) -> String {
    let added = service
        .post("/harnesses/claude/accounts", json!({ "name": name }))
        .await;
    added["quota"].as_str().unwrap().to_owned()
}

async fn sign_in(service: &Running, path: &str) {
    service.post(path, json!({})).await;
    wait_for("the code is asked", || async {
        let status = service.get(path).await;
        (status["flow"]["needs_code"] == true).then_some(())
    })
    .await;
    let code = json!({ "code": "good" });
    service
        .call(Method::POST, &format!("{path}/code"), Some(code))
        .await;
    wait_for("signed in", || async {
        let status = service.get(path).await;
        (status["flow"]["state"] == "succeeded").then_some(())
    })
    .await;
}

/// A chat with one message; its path.
async fn chat(service: &Running) -> String {
    let chat = service
        .post(
            &format!("/projects/{PROJECT}/chats"),
            json!({ "harness": "claude" }),
        )
        .await;
    let path = format!("/chats/{}", chat["id"].as_str().unwrap());
    let hi = json!({ "text": "Hi" });
    service.post(&format!("{path}/messages"), hi).await;
    path
}

async fn chat_with(service: &Running, chat: &str, what: &str, probe: fn(&Value) -> bool) -> Value {
    wait_for(what, || async {
        let view = service.get(chat).await;
        probe(&view).then_some(view)
    })
    .await
}

fn answered(view: &Value) -> bool {
    let entries = view["entries"].as_array().unwrap();
    entries.iter().any(|e| e["text"] == "Done.")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_account_is_added_signed_in_and_removed() {
    let claude = Claude::with_script(DONE);
    claude.says(true);
    let service = claude.start();
    service.new_task("Any").await;
    assert_eq!(add(&service, " Work ").await, "claude/work");
    let list = accounts(&service).await;
    assert_eq!(list.len(), 2);
    assert_eq!(list[1]["name"], "Work");
    assert_eq!(list[1]["signed_in"], false);
    let folder = claude.env.layout.root().join("accounts/claude/work");
    assert!(folder.is_dir());

    refused(
        &service,
        "/harnesses/claude/accounts",
        json!({ "name": "work" }),
        (StatusCode::CONFLICT, "account_name_taken"),
    )
    .await;
    refused(
        &service,
        "/harnesses/antigravity/accounts",
        json!({ "name": "Work" }),
        (StatusCode::UNPROCESSABLE_ENTITY, "accounts_unsupported"),
    )
    .await;

    sign_in(&service, WORK_SIGN_IN).await;
    let list = accounts(&service).await;
    assert_eq!(list[1]["signed_in"], true);
    assert!(folder.join("status.json").is_file(), "in its own folder");

    // New work goes to the default account, which cannot be taken away meanwhile.
    service.post(&format!("{WORK}/default"), json!({})).await;
    let chat = chat(&service).await;
    let view = chat_with(&service, &chat, "the answer", answered).await;
    assert_eq!(view["live"]["account"]["name"], "Work");
    let (status, answer) = service.call(Method::DELETE, WORK, None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(answer["error"]["code"], "account_in_use");
    assert_eq!(answer["error"]["used_by"][0]["kind"], "chat");
    let (status, _) = service
        .call(Method::POST, &format!("{WORK}/sign-out"), None)
        .await;
    assert_eq!(status, StatusCode::CONFLICT);

    service.post(&format!("{chat}/stop"), json!({})).await;
    chat_with(&service, &chat, "its end", |v| v["live"] == Value::Null).await;
    let renamed = json!({ "name": "Office" });
    let (_, view) = service.call(Method::PATCH, WORK, Some(renamed)).await;
    assert_eq!(view["harnesses"][0]["accounts"][1]["name"], "Office");
    let (status, view) = service
        .call(Method::POST, &format!("{WORK}/sign-out"), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{view}");
    assert_eq!(view["harnesses"][0]["accounts"][1]["signed_in"], false);
    assert!(!folder.join("status.json").exists());
    assert!(
        claude.dir.join("status.json").exists(),
        "the other one stays"
    );

    let (status, view) = service.call(Method::DELETE, WORK, None).await;
    assert_eq!(status, StatusCode::OK, "{view}");
    let left = view["harnesses"][0]["accounts"].as_array().unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0]["is_default"], true);
    assert!(!folder.exists());
    let (status, answer) = service.call(Method::GET, WORK_SIGN_IN, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{answer}");
    let (status, answer) = service.call(Method::DELETE, "/accounts/claude", None).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(answer["error"]["code"], "machine_account");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_human_goes_on_under_another_account() {
    let claude = Claude::with_script(EMPTY_THEN_DONE);
    claude.says(true);
    let conversation = format!("projects/x/fake-{}.jsonl", std::process::id());
    let old = claude.dir.join(&conversation);
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    std::fs::write(old, "{}\n").unwrap();
    let service = claude.start();
    service.new_task("Any").await;
    add(&service, "Work").await;
    sign_in(&service, WORK_SIGN_IN).await;
    let chat = chat(&service).await;
    chat_with(&service, &chat, "no credit", |v| {
        v["live"]["out_of_credit"] == true
    })
    .await;
    let list = accounts(&service).await;
    assert_eq!(
        (&list[0]["paused"], &list[1]["paused"]),
        (&json!(true), &json!(false))
    );

    let account = format!("{chat}/account");
    refused(
        &service,
        &account,
        json!({ "to": "claude/nobody" }),
        (StatusCode::NOT_FOUND, "unknown_account"),
    )
    .await;
    refused(
        &service,
        &account,
        json!({ "to": "codex" }),
        (StatusCode::UNPROCESSABLE_ENTITY, "invalid_setting"),
    )
    .await;
    let to = json!({ "to": "claude/work" });
    let (status, _) = service.call(Method::POST, &account, Some(to)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let view = chat_with(&service, &chat, "the answer", answered).await;
    assert_eq!(view["live"]["account"]["name"], "Work");
    let folder = claude.env.layout.root().join("accounts/claude/work");
    assert!(folder.join(conversation).is_file(), "it followed");
}

/// The state of a stopped run is kept in memory: the account chosen since is not missing there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stopped_run_takes_the_account_chosen_for_it() {
    let claude = Claude::with_script(DONE);
    let service = claude.start();
    add(&service, "Work").await;
    sign_in(&service, WORK_SIGN_IN).await;
    let task = service.new_task("Any").await;
    let run = format!("/executions/{}", service.run(&task).await);
    service.post(&format!("{run}/cancel"), json!({})).await;
    let agents = wait_for("stopped", || async {
        let view = service.get(&format!("{run}/agents")).await;
        (view["live"] == false).then_some(view)
    })
    .await;
    assert_ne!(agents["accounts"][0]["account"]["name"], "Work");

    let to = json!({ "to": "claude/work" });
    let (status, _) = (service.call(Method::POST, &format!("{run}/account"), Some(to))).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let agents = service.get(&format!("{run}/agents")).await;
    assert_eq!(agents["accounts"][0]["account"]["name"], "Work", "{agents}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_automatic_switch_stops_when_every_account_is_empty() {
    let claude = Claude::with_script(EMPTY_THEN_DONE);
    claude.says(true);
    let service = claude.start();
    service.new_task("Any").await;
    add(&service, "Work").await;
    sign_in(&service, WORK_SIGN_IN).await;
    add(&service, "Signed out").await;
    let on = json!({ "on": true });
    let (status, view) = service
        .call(Method::PUT, "/harnesses/claude/auto-switch", Some(on))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(view["harnesses"][0]["auto_switch"], true);
    // The conversation is nowhere: a new session starts, and finds nothing left either.
    let chat = chat(&service).await;
    let view = chat_with(&service, &chat, "no credit", |v| {
        v["live"]["out_of_credit"] == true
    })
    .await;
    let kinds = |view: &Value, kind: &str| {
        let entries = view["entries"].as_array().unwrap();
        entries.iter().filter(|e| e["kind"] == kind).count()
    };
    assert_eq!(kinds(&view, "out_of_credit"), 2, "{view:#}");
    let list = accounts(&service).await;
    let paused: Vec<&Value> = list.iter().map(|a| &a["paused"]).collect();
    assert_eq!(paused, [&json!(true), &json!(true), &json!(false)]);
    // Asking again what is left does not start the round again.
    service.call(Method::POST, "/accounts/refresh", None).await;
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    let view = service.get(&chat).await;
    assert_eq!(kinds(&view, "out_of_credit"), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_order_and_the_default_survive_a_restart() {
    let claude = Claude::with_script(DONE);
    let service = claude.start();
    add(&service, "Work").await;
    service
        .post(&format!("{WORK}/move"), json!({ "up": true }))
        .await;
    service.post(&format!("{WORK}/default"), json!({})).await;
    let preview = json!({ "projects": [PROJECT], "orchestration": "fake-flow" });
    let quotas = service.post("/launch-preview", preview).await["quotas"].clone();
    assert_eq!(quotas[0]["quota"], "claude/work");
    service.shutdown();
    let service = claude.start();
    let list = accounts(&service).await;
    assert_eq!(list[0]["quota"], "claude/work");
    assert_eq!(list[0]["is_default"], true);
    assert_eq!(list[1]["quota"], "claude");
}
