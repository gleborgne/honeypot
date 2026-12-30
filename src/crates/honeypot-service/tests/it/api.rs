//! Integration tests of the local API: a real service on a temporary data folder,
//! a copy of the example root folder, the fake harness and real HTTP / WebSocket.

use crate::common::*;
use futures_util::StreamExt;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

fn column<'a>(kanban: &'a Value, name: &str) -> &'a Vec<Value> {
    kanban["columns"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["column"] == name)
        .unwrap_or_else(|| panic!("no column {name}"))["tasks"]
        .as_array()
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn task_runs_through_a_human_gate_to_success() {
    let env = Env::no_repo();
    let service = env.start();
    let task = service.new_task("Add a greeting").await;

    let execution = service.run(&task).await;

    // The fake agent writes the plan, then the review gate waits for a human.
    let item = service.wait_for_inbox().await;
    assert_eq!(item["kind"], "review");
    assert_eq!(item["execution"], execution.as_str());
    assert_eq!(item["task"], task.as_str());
    let request = item["request"].as_str().unwrap().to_owned();

    let kanban = service.get(&format!("/projects/{PROJECT}/kanban")).await;
    assert_eq!(column(&kanban, "to_review").len(), 1);
    assert!(column(&kanban, "todo").is_empty());
    // The card carries the human name of the project (`project.yaml`).
    assert_eq!(column(&kanban, "to_review")[0]["project_name"], "Demo");

    // Step times come from the journal: the agent step ran and ended, the gate waits.
    let view = service.get(&format!("/executions/{execution}")).await;
    let time = |v: &Value| v.as_str().unwrap().parse::<jiff::Timestamp>().unwrap();
    let spec = &view["steps"]["spec"];
    assert!(
        time(&spec["started_at"]) <= time(&spec["ended_at"]),
        "{spec}"
    );
    let gate = &view["steps"]["plan-review"];
    assert!(gate["started_at"].is_string(), "{gate}");
    assert!(gate["ended_at"].is_null(), "{gate}");
    assert!(time(&spec["ended_at"]) <= time(&gate["started_at"]));

    let artifacts = service
        .get(&format!("/executions/{execution}/artifacts"))
        .await;
    assert!(
        artifacts
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["name"] == "plan.md"),
        "artifacts: {artifacts}"
    );

    // A wrong kind of answer is refused, the right one goes through.
    let (status, error) = service
        .call(
            Method::POST,
            &format!("/inbox/{request}/answer"),
            Some(json!({ "decision": "deny" })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{error}");
    assert_eq!(error["error"]["code"], "wrong_answer_kind");

    service
        .post(
            &format!("/inbox/{request}/answer"),
            json!({ "kind": "approve" }),
        )
        .await;

    let view = service.wait_for_status(&execution, "succeeded").await;
    assert_eq!(view["task"], task.as_str());
    assert!(view["pending"].as_array().unwrap().is_empty());

    let kanban = service.get("/kanban").await;
    assert_eq!(column(&kanban, "done").len(), 1);
    assert!(
        service.get("/inbox").await["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    let detail = service
        .get(&format!("/projects/{PROJECT}/tasks/{task}"))
        .await;
    assert_eq!(detail["executions"].as_array().unwrap().len(), 1);
    // Its agents had nobody to talk to.
    assert_eq!(detail["executions"][0]["coordination"]["messages"], 0);
    assert_eq!(detail["status"], "succeeded");

    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn kanban_has_every_column_and_follows_the_tasks() {
    let env = Env::no_repo();
    let service = env.start();
    let first = service.new_task("First").await;
    let second = service.new_task("Second").await;

    // `second` waits for `first`.
    service
        .call(
            Method::PUT,
            &format!("/projects/{PROJECT}/tasks/{second}/dependencies/{first}"),
            None,
        )
        .await;
    // ... and cycles are refused.
    let (status, error) = service
        .call(
            Method::PUT,
            &format!("/projects/{PROJECT}/tasks/{first}/dependencies/{second}"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(error["error"]["code"], "dependency_cycle");

    let kanban = service.get(&format!("/projects/{PROJECT}/kanban")).await;
    let names: Vec<&str> = kanban["columns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["column"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "todo",
            "in_progress",
            "waiting_answer",
            "to_review",
            "done",
            "failed",
            "cancelled",
            "paused_quota",
            "interrupted"
        ]
    );
    let todo = column(&kanban, "todo");
    assert_eq!(todo.len(), 2);
    let blocked: Vec<bool> = todo
        .iter()
        .map(|t| t["blocked"].as_bool().unwrap())
        .collect();
    assert_eq!(blocked, [false, true]);

    // A blocked task cannot start.
    let (status, error) = service
        .call(
            Method::POST,
            &format!("/projects/{PROJECT}/tasks/{second}/executions"),
            Some(json!({ "orchestration": ORCHESTRATION })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["error"]["code"], "task_blocked");

    // Running the first one moves its card; the global kanban sees it too.
    service.run(&first).await;
    service.wait_for_inbox().await;
    let global = service.get("/kanban").await;
    assert_eq!(column(&global, "to_review").len(), 1);
    assert!(global.get("activity").is_none());
    let batch = service.get("/kanban?activity=true").await;
    let activity = &batch["activity"][0];
    assert_eq!(
        activity["id"],
        column(&global, "to_review")[0]["latest_execution"]
    );
    assert!(activity["pending"][0]["kind"].is_string());
    assert!(activity["pending"][0].get("input").is_none());
    assert_eq!(column(&global, "todo").len(), 1);

    // Update and delete.
    let updated = service
        .call(
            Method::PATCH,
            &format!("/projects/{PROJECT}/tasks/{second}"),
            Some(json!({ "title": "Second, renamed" })),
        )
        .await;
    assert_eq!(updated.1["title"], "Second, renamed");
    let (status, _) = service
        .call(
            Method::DELETE,
            &format!("/projects/{PROJECT}/tasks/{second}"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let kanban = service.get(&format!("/projects/{PROJECT}/kanban")).await;
    assert!(column(&kanban, "todo").is_empty());

    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn api_requires_the_token() {
    let env = Env::no_repo();
    let service = env.start();
    let http = reqwest::Client::builder().no_proxy().build().unwrap();

    let misplaced = http
        .get(service.url("/status"))
        .bearer_auth(&service.token)
        .header("x-honeypot-machine", "not-this-machine")
        .send()
        .await
        .unwrap();
    assert_eq!(misplaced.status(), StatusCode::CONFLICT);
    assert_eq!(service.get("/chat-count/waiting").await, 0);

    let anonymous = http.get(service.url("/status")).send().await.unwrap();
    assert_eq!(anonymous.status(), StatusCode::UNAUTHORIZED);

    let wrong = http
        .get(service.url("/projects"))
        .bearer_auth("not-the-token")
        .send()
        .await
        .unwrap();
    assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);

    // The token in the query string is only for WebSocket upgrades.
    let query = http
        .get(format!(
            "{}?token={}",
            service.url("/status"),
            service.token
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(query.status(), StatusCode::UNAUTHORIZED);

    let health = http
        .get(format!("http://{}/health", service.addr))
        .send()
        .await
        .unwrap();
    assert_eq!(health.status(), StatusCode::OK);

    let ok = service.get("/status").await;
    assert!(ok["live_executions"].as_array().unwrap().is_empty());

    // The WebSocket is protected too.
    let ws = connect_async(format!("ws://{}/api/v1/events", service.addr)).await;
    assert!(ws.is_err());

    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn websocket_streams_events_with_catch_up() {
    let env = Env::no_repo();
    let service = env.start();
    let task = service.new_task("Watched").await;
    let execution = service.run(&task).await;
    service.wait_for_inbox().await;

    // Connect after the fact: the journal is replayed from the start, then live.
    let url = format!(
        "ws://{}/api/v1/events?execution={execution}&since=1&token={}",
        service.addr, service.token
    );
    let (mut socket, _) = connect_async(url).await.unwrap();

    let mut frames: Vec<Value> = Vec::new();
    let mut approved = false;
    let outcome = tokio::time::timeout(TIMEOUT, async {
        while let Some(message) = socket.next().await {
            let Message::Text(text) = message.unwrap() else {
                continue;
            };
            let frame: Value = serde_json::from_str(text.as_str()).unwrap();
            let event = frame["envelope"]["event"].clone();
            frames.push(frame);
            if !approved && event["type"] == "human_requested" {
                // Answer through the API while the socket is open.
                let request = event["request"].as_str().unwrap();
                service
                    .post(
                        &format!("/executions/{execution}/requests/{request}/answer"),
                        json!({ "kind": "approve" }),
                    )
                    .await;
                approved = true;
            }
            if event["type"] == "status_changed" && event["status"] == "succeeded" {
                return;
            }
        }
        panic!("the stream closed early");
    })
    .await;
    assert!(outcome.is_ok(), "frames so far: {frames:?}");

    assert_eq!(frames[0]["type"], "hello");
    let seqs: Vec<u64> = frames
        .iter()
        .filter(|f| f["type"] == "journal")
        .map(|f| f["envelope"]["seq"].as_u64().unwrap())
        .collect();
    assert!(seqs.len() >= 5, "{seqs:?}");
    assert!(
        seqs.windows(2).all(|w| w[0] < w[1]),
        "no duplicates, in order: {seqs:?}"
    );
    assert_eq!(seqs[0], 1, "the catch-up starts at the requested seq");
    assert!(frames.iter().all(|f| f["type"] != "lagged"));

    // The task journal is streamed too (the execution was recorded on the task).
    let url = format!(
        "ws://{}/api/v1/events?task={task}&task_since=1",
        service.addr
    );
    let mut request = url.into_client_request().unwrap();
    request.headers_mut().insert(
        "Authorization",
        format!("Bearer {}", service.token).parse().unwrap(),
    );
    let (mut socket, _) = connect_async(request).await.unwrap();
    let mut types = Vec::new();
    tokio::time::timeout(TIMEOUT, async {
        while let Some(Ok(Message::Text(text))) = socket.next().await {
            let frame: Value = serde_json::from_str(text.as_str()).unwrap();
            let kind = frame["envelope"]["event"]["type"]
                .as_str()
                .map(str::to_owned);
            if let Some(kind) = kind {
                types.push(kind);
            }
            if types.iter().any(|t| t == "execution_created") {
                return;
            }
        }
    })
    .await
    .expect("task events");
    assert!(types.iter().any(|t| t == "task_created"), "{types:?}");

    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn restart_after_a_crash_marks_the_running_execution_interrupted() {
    let env = Env::no_repo();
    let service = Running::start(env.config_with_script(
        "turns: [{ events: [{ type: message, text: Working. }], hang: true }]",
    ));
    let task = service.new_task("Survives a crash").await;
    let execution = service.run(&task).await;
    let events = format!("/executions/{execution}/events");
    wait_for("the agent at work", || async {
        let events = service.get(&events).await.to_string();
        events.contains("Working.").then_some(())
    })
    .await;
    // The service dies while the agent works.
    service.crash();

    let service = env.start();
    // The task comes back from the journal, the execution from its own journal.
    let kanban = service.get(&format!("/projects/{PROJECT}/kanban")).await;
    assert!(column(&kanban, "todo").is_empty());
    let interrupted = column(&kanban, "interrupted");
    assert_eq!(interrupted.len(), 1, "{kanban}");
    assert_eq!(interrupted[0]["id"], task.as_str());

    let view = service.get(&format!("/executions/{execution}")).await;
    assert_eq!(view["status"], "interrupted");
    assert_eq!(view["live"], false);
    // Nothing is left to answer: the agent processes died with the service.
    assert!(
        service.get("/inbox").await["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    let status = service.get("/status").await;
    assert_eq!(status["startup"]["interrupted"], json!([execution]));

    // The task can be run again.
    service.run(&task).await;
    service.wait_for_inbox().await;
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn clean_shutdown_writes_snapshots_that_the_next_start_uses() {
    let env = Env::no_repo();
    let service = env.start();
    let task = service.new_task("Snapshotted").await;
    service.shutdown();

    assert!(
        std::fs::read_dir(env.task_folder(&task).snapshots())
            .unwrap()
            .next()
            .is_some(),
        "the task journal was snapshotted"
    );
    assert!(
        std::fs::read_dir(env.layout.global_snapshots())
            .unwrap()
            .next()
            .is_some(),
        "the global journal was snapshotted"
    );

    let service = env.start();
    let status = service.get("/status").await;
    assert!(status["startup"]["global_snapshot"].is_number(), "{status}");
    assert!(
        status["startup"]["task_snapshots"][&task].is_number(),
        "{status}"
    );
    let tasks = service.get(&format!("/projects/{PROJECT}/tasks")).await;
    assert_eq!(tasks[0]["id"], task.as_str());
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn catalog_reloads_without_touching_running_executions() {
    let env = Env::no_repo();
    let service = env.start();
    let task = service.new_task("Frozen config").await;
    service.run(&task).await;
    service.wait_for_inbox().await;

    let agents = service.get("/catalog/agents").await;
    assert!(
        agents
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["name"] == "fake-analyst")
    );
    assert!(service.get("/catalog/diagnostics").await["diagnostics"].is_array());

    // Break the orchestration: the diagnostics report it, the execution goes on.
    std::fs::write(
        env.root.join("orchestrations/fake-flow.yaml"),
        "name: fake-flow\nsteps:\n  - id: spec\n    type: agent\n    agent: nobody\n",
    )
    .unwrap();
    std::fs::write(
        env.root.join("agents/late.yaml"),
        "name: late\nharness: fake\ninstructions: x\n",
    )
    .unwrap();
    let reloaded = service.post("/catalog/reload", json!({})).await;
    assert_eq!(reloaded["has_errors"], true);

    let diagnostics = service.get("/catalog/diagnostics?lang=fr").await;
    assert_eq!(diagnostics["has_errors"], true);
    let messages: Vec<&str> = diagnostics["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["message"].as_str().unwrap())
        .collect();
    assert!(
        messages.iter().any(|m| m.contains("introuvable")),
        "{messages:?}"
    );
    let agents = service.get("/catalog/agents").await;
    assert!(
        agents
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["name"] == "late")
    );

    let inbox = service.get("/inbox").await;
    assert_eq!(
        inbox["items"].as_array().unwrap().len(),
        1,
        "the running execution is unaffected"
    );
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn root_folder_is_watched() {
    let env = Env::no_repo();
    let mut config = env.config();
    config.watch_root = true;
    let service = Running::start(config);

    std::fs::write(
        env.root.join("agents/watched.yaml"),
        "name: watched\nharness: fake\ninstructions: x\n",
    )
    .unwrap();
    wait_for("the new agent", || async {
        let agents = service.get("/catalog/agents").await;
        agents
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["name"] == "watched")
            .then_some(())
    })
    .await;
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cancel_a_running_execution() {
    let env = Env::no_repo();
    let service = env.start();
    let task = service.new_task("To cancel").await;
    let execution = service.run(&task).await;
    service.wait_for_inbox().await;

    service
        .post(&format!("/executions/{execution}/cancel"), json!({}))
        .await;
    service.wait_for_status(&execution, "cancelled").await;
    let kanban = service.get("/kanban").await;
    assert_eq!(column(&kanban, "cancelled").len(), 1);

    let (status, error) = service
        .call(
            Method::POST,
            &format!("/executions/{execution}/cancel"),
            Some(json!({})),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["error"]["code"], "not_running");
    service.shutdown();
}
