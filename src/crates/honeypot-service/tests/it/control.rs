//! Execution control (pause, cancel a step, go back), cockpit extras and planning of
//! the `To do` column, through the real API with the fake harness.

use crate::common::*;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

fn todo_titles(kanban: &Value) -> Vec<String> {
    kanban["columns"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["column"] == "todo")
        .unwrap()["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["title"].as_str().unwrap().to_owned())
        .collect()
}

async fn next_request(service: &Running, other_than: &str) -> Value {
    wait_for("a new inbox item", || async {
        let inbox = service.get("/inbox").await;
        inbox["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["request"] != other_than)
            .cloned()
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_agent_runs_a_task_without_a_recipe() {
    let env = Env::new();
    let service = env.start();
    let task = service.new_task("Free-form").await;
    let path = format!("/projects/{PROJECT}/tasks/{task}/executions");
    let (status, error) = service
        .call(
            Method::POST,
            &path,
            Some(json!({ "orchestration": "agent:nope" })),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{error}");
    assert_eq!(error["error"]["code"], "unknown_orchestration");

    let run = service
        .post(&path, json!({ "orchestration": "agent:fake-analyst" }))
        .await;
    let review = service.wait_for_inbox().await;
    assert_eq!(review["kind"], "review", "{review}");
    let detail = service.get(&format!("/tasks/{task}")).await;
    // The two built-in steps are not a progress worth showing.
    assert!(detail["progress"].is_null(), "{detail}");
    service
        .post(
            &format!("/inbox/{}/answer", review["request"].as_str().unwrap()),
            json!({ "kind": "approve" }),
        )
        .await;
    service
        .wait_for_status(run["id"].as_str().unwrap(), "succeeded")
        .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_launch_chooses_the_model_and_the_effort_of_its_agent() {
    let env = Env::new();
    let service = env.start();
    let task = service.new_task("With another model").await;
    let path = format!("/tasks/{task}/executions");
    let body = |orchestration: &str, model: &str| {
        json!({
            "orchestration": orchestration,
            "engine": { "model": model, "effort": "high" },
        })
    };
    for (orchestration, model, code) in [
        ("agent:fake-analyst", "--danger", "invalid_model"),
        ("fake-flow", "opus", "engine_of_recipe"),
    ] {
        let (status, error) = service
            .call(Method::POST, &path, Some(body(orchestration, model)))
            .await;
        assert!(status.is_client_error(), "{error}");
        assert_eq!(error["error"]["code"], code);
    }
    let mut invalid = body("agent:fake-analyst", "opus");
    invalid["engine"]["harness"] = json!("acp");
    let (status, error) = service.call(Method::POST, &path, Some(invalid)).await;
    assert!(status.is_client_error(), "{error}");
    assert_eq!(error["error"]["code"], "invalid_harness");

    let run = service
        .post(&path, body("agent:fake-analyst", "opus"))
        .await;
    let run = run["id"].as_str().unwrap();
    service.wait_for_inbox().await;
    let view = service.get(&format!("/executions/{run}")).await;
    let agent = &view["step_agents"]["work"][0];
    assert_eq!(agent["model"], "opus", "{view}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pause_resume_rewind_and_cancel_a_step() {
    let env = Env::new();
    let service = env.start();
    let task = service.new_task("Controlled").await;
    let execution = service.run(&task).await;
    let first = service.wait_for_inbox().await;
    let first_request = first["request"].as_str().unwrap().to_owned();
    let base = format!("/executions/{execution}");

    // The workspace and the running step are in the view.
    let view = service.get(&base).await;
    assert_eq!(view["workspace"]["mode"], "worktree");
    assert_eq!(view["workspace"]["repos"][0]["name"], "app");
    assert!(
        view["workspace"]["repos"][0]["branch"]
            .as_str()
            .unwrap()
            .starts_with("hp/"),
        "{view}"
    );
    assert_eq!(view["running_steps"], json!(["plan-review"]));

    // Pause wins over the waiting statuses, and stays in the "in progress" column.
    let view = service.post(&format!("{base}/pause"), json!({})).await;
    assert_eq!(view["status"], "paused");
    let detail = service
        .get(&format!("/projects/{PROJECT}/tasks/{task}"))
        .await;
    assert_eq!(detail["column"], "in_progress");
    let view = service.post(&format!("{base}/resume"), json!({})).await;
    assert_eq!(view["status"], "waiting_review");

    // Going back before the review gate: no checkpoint there.
    let (status, error) = service
        .call(
            Method::POST,
            &format!("{base}/rewind"),
            Some(json!({ "step": "plan-review" })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "no_checkpoint");
    // Going back before the agent step: it runs again, then the gate asks again.
    // The execution applies it on its own task: the answer comes first.
    service
        .post(&format!("{base}/rewind"), json!({ "step": "spec" }))
        .await;
    let second = next_request(&service, &first_request).await;
    let view = service.get(&base).await;
    assert_eq!(view["rewinds"][0]["to"], "spec");
    assert_eq!(second["kind"], "review");
    let second_request = second["request"].as_str().unwrap().to_owned();

    // Cancelling the gate step: it fails and asks the human what to do (on_error).
    let (status, error) = service
        .call(
            Method::POST,
            &format!("{base}/steps/cancel"),
            Some(json!({ "step": "spec" })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "step_not_running");
    let (status, cancelled) = service
        .call(Method::POST, &format!("{base}/steps/cancel"), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{cancelled}");
    assert_eq!(cancelled["step"], "plan-review");
    let failure = next_request(&service, &second_request).await;
    assert_eq!(failure["kind"], "step_failure");
    service
        .post(
            &format!("/inbox/{}/answer", failure["request"].as_str().unwrap()),
            json!({ "kind": "skip" }),
        )
        .await;
    let view = service.wait_for_status(&execution, "succeeded").await;
    assert_eq!(view["steps"]["plan-review"]["state"], "skipped");
    assert!(view["running_steps"].as_array().unwrap().is_empty());

    // The journal kept everything: both review requests, the withdrawals, the rewind.
    let events = service.get(&format!("{base}/events")).await;
    let types: Vec<&str> = events["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["event"]["type"].as_str().unwrap())
        .collect();
    assert!(types.contains(&"rewound"), "{types:?}");
    assert!(types.contains(&"requests_withdrawn"), "{types:?}");
    assert!(types.contains(&"workspace_prepared"), "{types:?}");

    // Not running any more.
    let (status, error) = service
        .call(Method::POST, &format!("{base}/pause"), Some(json!({})))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["error"]["code"], "not_running");
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn agents_and_harnesses() {
    let env = Env::new();
    let service = env.start();
    let task = service.new_task("Extras").await;
    let execution = service.run(&task).await;
    service.wait_for_inbox().await;

    let agents = service
        .get(&format!("/executions/{execution}/agents"))
        .await;
    assert_eq!(agents["live"], true);
    let list = agents["agents"].as_array().unwrap();
    assert_eq!(list.len(), 1, "{agents}");
    assert_eq!(list[0]["name"], "fake-analyst");
    assert_eq!(list[0]["step"], "spec");
    assert_eq!(list[0]["harness"], "fake");
    assert_eq!(list[0]["status"], "succeeded");
    // Its last journal event (the status change at the end of its turn).
    let last: jiff::Timestamp = list[0]["last_activity_at"]
        .as_str()
        .unwrap_or_else(|| panic!("no last activity: {agents}"))
        .parse()
        .unwrap();
    assert!(last <= jiff::Timestamp::now());
    // The same fact in what its events show; nothing runs any more, nothing is waited for.
    let pulse = &list[0]["pulse"];
    assert_eq!(pulse["seen_at"], list[0]["last_activity_at"], "{agents}");
    assert_eq!(pulse["actions"], json!([]), "{agents}");
    assert!(list[0].get("wait").is_none(), "{agents}");

    let harnesses = service.get("/harnesses").await;
    assert_eq!(harnesses["running"], 0);
    assert!(harnesses["harnesses"].is_array(), "{harnesses}");

    let (status, _) = service
        .call(Method::GET, "/executions/nope/agents", None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn agent_lanes_of_an_ended_execution_survive_a_restart() {
    let env = Env::new();
    let service = env.start();
    let task = service.new_task("Lanes").await;
    let execution = service.run(&task).await;
    service.wait_for_inbox().await;
    service
        .post(&format!("/executions/{execution}/cancel"), json!({}))
        .await;
    service.wait_for_status(&execution, "cancelled").await;

    let path = format!("/executions/{execution}/agents");
    let agents = service.get(&path).await;
    assert_eq!(agents["live"], false, "{agents}");
    let list = agents["agents"].as_array().unwrap();
    assert_eq!(list.len(), 1, "{agents}");
    assert_eq!(list[0]["name"], "fake-analyst");
    assert_eq!(list[0]["role"], "step_agent");
    assert_eq!(list[0]["step"], "spec");
    assert_eq!(list[0]["harness"], "fake");
    assert_eq!(list[0]["status"], "succeeded");

    // A new service process knows nothing but the journal.
    service.shutdown();
    let service = env.start();
    let again = service.get(&path).await;
    assert_eq!(again["live"], false);
    assert_eq!(again["agents"], agents["agents"]);
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn todo_order_and_planned_launches() {
    let env = Env::new();
    let service = env.start();
    let a = service.new_task("A").await;
    let b = service.new_task("B").await;
    let c = service.new_task("C").await;
    let kanban = format!("/projects/{PROJECT}/kanban");
    assert_eq!(todo_titles(&service.get(&kanban).await), ["A", "B", "C"]);

    // Ordered tasks first, the others after them by creation date.
    let (status, order) = service
        .call(
            Method::PUT,
            &format!("/projects/{PROJECT}/todo-order"),
            Some(json!({ "tasks": [c, a] })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{order}");
    assert_eq!(order["tasks"], json!([c, a]));
    assert_eq!(todo_titles(&service.get(&kanban).await), ["C", "A", "B"]);
    let (status, _) = service
        .call(
            Method::PUT,
            &format!("/projects/{PROJECT}/todo-order"),
            Some(json!({ "tasks": ["nope"] })),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // A plan reopens the task and can be cancelled.
    service.post(&format!("/tasks/{a}/close"), json!({})).await;
    let schedule = |task: &str| format!("/projects/{PROJECT}/tasks/{task}/schedule");
    let (status, view) = service
        .call(
            Method::PUT,
            &schedule(&a),
            Some(json!({ "at": "2099-01-01T08:00:00Z", "orchestration": ORCHESTRATION })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{view}");
    assert!(view["closed_at"].is_null());
    assert_eq!(view["scheduled"]["at"], "2099-01-01T08:00:00Z");
    assert_eq!(view["scheduled"]["mode"], "worktree");
    let (status, view) = service.call(Method::DELETE, &schedule(&a), None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(view["scheduled"].is_null());
    let (status, error) = service
        .call(
            Method::PUT,
            &schedule(&a),
            Some(json!({ "at": "2099-01-01T08:00:00Z", "orchestration": "nope" })),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(error["error"]["code"], "unknown_orchestration");

    // A plan whose time has come starts by itself and disappears.
    let (status, _) = service
        .call(
            Method::PUT,
            &schedule(&b),
            Some(json!({ "at": "2020-01-01T00:00:00Z", "orchestration": ORCHESTRATION })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    // The run exists a moment before its plan is removed.
    wait_for("the planned launch, without its plan", || async {
        let detail = service.get(&format!("/projects/{PROJECT}/tasks/{b}")).await;
        let started = !detail["latest_execution"].is_null();
        (started && detail["scheduled"].is_null()).then_some(())
    })
    .await;
    assert_eq!(todo_titles(&service.get(&kanban).await), ["C", "A"]);
    service.shutdown();
}
