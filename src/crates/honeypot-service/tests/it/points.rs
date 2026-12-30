//! The points of a task: one identity for ever, sent exactly once whatever stops the service,
//! and given back to the agents that resume.

use std::path::Path;

use crate::common::*;
use crate::documents::start as start_team;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

/// The review of [`ORCHESTRATION`] sends the corrections back to its first step.
const CORRECTED_FLOW: &str = r#"
name: fake-flow
steps:
  - id: spec
    type: agent
    agent: fake-analyst
    input: task.md
    output: plan.md
  - id: plan-review
    type: human_gate
    kind: review
    show: plan.md
    on_reject: { goto: spec }
"#;

/// The service dies, and the journal loses everything from the first event `from` accepts: what
/// is on disk when the power goes between two lines.
pub fn cut(journal: &Path, mut from: impl FnMut(&Value) -> bool) {
    let text = std::fs::read_to_string(journal).unwrap();
    let mut kept = String::new();
    let mut found = false;
    for line in text.lines() {
        let envelope: Value = serde_json::from_str(line).unwrap();
        found = found || from(&envelope["event"]);
        if !found {
            kept.push_str(line);
            kept.push('\n');
        }
    }
    assert!(found, "nothing to cut in {text}");
    std::fs::write(journal, kept).unwrap();
}

/// The line that says the points went out.
pub fn is_sent(event: &Value) -> bool {
    event["type"] == "points_submitted" && event["ids"].as_array().is_some_and(|i| !i.is_empty())
}

fn is_run(event: &Value) -> bool {
    event["type"] == "execution_created"
}

pub async fn add(service: &Running, task: &str, text: &str, replaces: Option<u64>) {
    let body = json!({ "text": text, "review": false, "replaces": replaces });
    service.post(&format!("/tasks/{task}/points"), body).await;
}

pub async fn points(service: &Running, task: &str) -> Vec<Value> {
    let view = service.get(&format!("/tasks/{task}")).await;
    view["points"].as_array().unwrap().clone()
}

pub fn id(point: &Value) -> u64 {
    point["id"].as_u64().unwrap()
}

/// Launches with `points`; the answer of the service.
async fn launch(service: &Running, task: &str, points: &[u64]) -> (StatusCode, Value) {
    let path = format!("/tasks/{task}/executions");
    let body = json!({ "orchestration": ORCHESTRATION, "points": points });
    service.call(Method::POST, &path, Some(body)).await
}

async fn runs(service: &Running, task: &str) -> Vec<String> {
    let view = service.get(&format!("/tasks/{task}/executions")).await;
    let list = view["executions"].as_array().or(view.as_array()).unwrap();
    let ids = list.iter().map(|e| e["id"].as_str().unwrap().to_owned());
    ids.collect()
}

/// A task with two points, the first one launched: `(task, id of the first point, run)`.
async fn launched(service: &Running) -> (String, u64, String) {
    let task = service.new_task("Points").await;
    add(service, &task, "Blue button", None).await;
    add(service, &task, "Left out", None).await;
    let first = id(&points(service, &task).await[0]);
    let (status, run) = launch(service, &task, &[first]).await;
    assert_eq!(status, StatusCode::CREATED, "{run}");
    let run = run["id"].as_str().unwrap().to_owned();
    service.wait_for_status(&run, "waiting_review").await;
    (task, first, run)
}

/// The first point went to `run` and to no other; the second one still waits.
async fn sent_once(service: &Running, task: &str, first: u64, run: &str) {
    let now = points(service, task).await;
    assert_eq!(now[0]["submitted"], run, "{now:?}");
    assert_eq!(now[1]["submitted"], Value::Null, "{now:?}");
    assert_eq!(id(&now[0]), first);
    assert_eq!(now[0]["rounds"].as_array().unwrap().len(), 1, "{now:?}");
    assert_eq!(now[0]["promised"], Value::Null, "{now:?}");
    assert_eq!(runs(service, task).await, [run]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_after_the_launch_does_not_send_the_points_twice() {
    for lost in [is_sent as fn(&Value) -> bool, is_run] {
        let env = Env::new();
        let service = env.start();
        let (task, first, run) = launched(&service).await;
        service.crash();
        cut(&env.task_folder(&task).events(), lost);

        let service = env.start();
        sent_once(&service, &task, first, &run).await;
        // Said for good: the next start has nothing left to find out.
        service.crash();
        let service = env.start();
        sent_once(&service, &task, first, &run).await;
        service.shutdown();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_before_the_launch_gives_the_points_back() {
    let env = Env::new();
    let service = env.start();
    let (task, first, run) = launched(&service).await;
    service.crash();
    let folder = env.task_folder(&task);
    cut(&folder.events(), is_run);
    std::fs::remove_dir_all(folder.run_dir(&run.as_str().into())).unwrap();

    let service = env.start();
    assert!(runs(&service, &task).await.is_empty());
    assert_eq!(points(&service, &task).await[0]["submitted"], Value::Null);
    let (status, again) = launch(&service, &task, &[first]).await;
    assert_eq!(status, StatusCode::CREATED, "{again}");
    let run = again["id"].as_str().unwrap();
    sent_once(&service, &task, first, run).await;
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_after_a_planned_launch_does_not_launch_it_again() {
    let env = Env::new();
    let service = env.start();
    let task = service.new_task("Points tonight").await;
    add(&service, &task, "Blue button", None).await;
    add(&service, &task, "Left out", None).await;
    let first = id(&points(&service, &task).await[0]);
    let run = planned(&service, &task, &[first]).await;
    service.crash();
    cut(&env.task_folder(&task).events(), is_sent);

    let service = env.start();
    let view = service.get(&format!("/tasks/{task}")).await;
    assert_eq!(view["scheduled"], Value::Null, "{view}");
    sent_once(&service, &task, first, &run).await;
    service.shutdown();
}

/// Plans a launch that is already due; its run, once it waits for the human.
async fn planned(service: &Running, task: &str, points: &[u64]) -> String {
    let plan =
        json!({ "at": "2020-01-01T00:00:00Z", "orchestration": ORCHESTRATION, "points": points });
    let path = format!("/projects/{PROJECT}/tasks/{task}/schedule");
    let (status, body) = service.call(Method::PUT, &path, Some(plan)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let run = wait_for("the planned launch", || async {
        runs(service, task).await.first().cloned()
    })
    .await;
    service.wait_for_status(&run, "waiting_review").await;
    run
}

/// The plan becomes due while the human launches the task.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_plan_due_during_a_launch_does_not_launch_again() {
    let env = Env::new();
    std::fs::write(env.repo.join(".gitattributes"), "slow.txt filter=slow\n").unwrap();
    std::fs::write(env.repo.join("slow.txt"), "slow\n").unwrap();
    git(&env.repo, &["add", "."]);
    git(&env.repo, &["commit", "-m", "slow"]);
    // Longer than the time between two looks at the plans.
    git(&env.repo, &["config", "filter.slow.smudge", "sleep 7; cat"]);
    let service = env.start();
    let task = service.new_task("Now or tonight").await;
    let at = jiff::Timestamp::now() + std::time::Duration::from_secs(3);
    let plan = json!({ "at": at.to_string(), "orchestration": ORCHESTRATION });
    let path = format!("/projects/{PROJECT}/tasks/{task}/schedule");
    let (status, body) = service.call(Method::PUT, &path, Some(plan)).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, run) = launch(&service, &task, &[]).await;
    assert_eq!(status, StatusCode::CREATED, "{run}");
    assert!(jiff::Timestamp::now() > at + std::time::Duration::from_secs(2));
    // Behind the planned launch, if it waits for its turn.
    add(&service, &task, "Later", None).await;
    let started = run["id"].as_str().unwrap().to_owned();
    assert_eq!(runs(&service, &task).await, [started]);
    // Consumed by the launch, not refused.
    let journal = std::fs::read_to_string(env.task_folder(&task).events()).unwrap();
    assert!(!journal.contains("cannot start"), "{journal}");
    service.shutdown();
}

/// The service stops between the run and the end of the plan: with points, or without any.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_plan_the_service_could_not_drop_is_never_launched_twice() {
    let is_dropped = |event: &Value| event["type"] == "launch_unscheduled";
    for with_points in [true, false] {
        for lost in [is_dropped as fn(&Value) -> bool, is_run] {
            let env = Env::new();
            let service = env.start();
            let task = service.new_task("Points tonight").await;
            add(&service, &task, "Blue button", None).await;
            add(&service, &task, "Left out", None).await;
            let first = id(&points(&service, &task).await[0]);
            let given = if with_points { vec![first] } else { vec![] };
            let run = planned(&service, &task, &given).await;
            service.crash();
            cut(&env.task_folder(&task).events(), lost);

            let service = env.start();
            // Long enough for a plan that is due to start.
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            assert_eq!(runs(&service, &task).await, [run.as_str()]);
            let view = service.get(&format!("/tasks/{task}")).await;
            assert_eq!(view["scheduled"], Value::Null, "{view}");
            let sent = points(&service, &task).await[0]["submitted"].clone();
            let expected = with_points.then_some(run.as_str());
            assert_eq!(sent, json!(expected));
            service.shutdown();
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_launch_that_fails_gives_the_points_back_at_once() {
    let env = Env::new();
    let service = env.start();
    let task = service.new_task("Points").await;
    add(&service, &task, "Blue button", None).await;
    let first = id(&points(&service, &task).await[0]);
    // No run can have its folder.
    let runs_folder = env.task_folder(&task).runs();
    std::fs::write(&runs_folder, "in the way").unwrap();
    let (status, error) = launch(&service, &task, &[first]).await;
    assert_eq!(error["error"]["code"], "start_failed", "{status} {error}");
    assert_eq!(points(&service, &task).await[0]["submitted"], Value::Null);
    std::fs::remove_file(&runs_folder).unwrap();
    let (status, run) = launch(&service, &task, &[first]).await;
    assert_eq!(status, StatusCode::CREATED, "{run}");
    service.shutdown();
}

/// A run that waits for a review, and the point sent as a correction:
/// `(task, run, id of the point)`.
async fn corrected(env: &Env, service: &Running) -> (String, String, u64) {
    let task = service.new_task("Points").await;
    let run = service.run(&task).await;
    let review = service.wait_for_inbox().await["request"].clone();
    add(service, &task, "Wrong colour", None).await;
    let point = id(&points(service, &task).await[0]);
    send_review(service, &task, &review, point).await;
    wait_for("the next review", || async {
        let inbox = service.get("/inbox").await;
        (inbox["items"][0]["request"].is_string() && inbox["items"][0]["request"] != review)
            .then_some(())
    })
    .await;
    assert_eq!(answers(env, &run), 1);
    (task, run, point)
}

async fn send_review(service: &Running, task: &str, request: &Value, point: u64) {
    let body = json!({ "request": request, "points": [point], "comment": "Line comment" });
    let path = format!("/tasks/{task}/points/review");
    service.post(&path, body).await;
}

/// How many times the correction was given to the run.
fn answers(env: &Env, run: &str) -> usize {
    let journal = env.folder_of(run).run_events(&run.into());
    let text = std::fs::read_to_string(journal).unwrap();
    let answers = text.lines().filter(|l| l.contains("human_answered"));
    answers.filter(|l| l.contains("Wrong colour")).count()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_after_a_review_answer_does_not_send_the_points_twice() {
    let env = Env::new();
    std::fs::write(
        env.root.join("orchestrations/fake-flow.yaml"),
        CORRECTED_FLOW,
    )
    .unwrap();
    let service = env.start();
    let (task, run, point) = corrected(&env, &service).await;
    service.crash();
    cut(&env.task_folder(&task).events(), is_sent);

    let service = env.start();
    let now = points(&service, &task).await;
    assert_eq!((id(&now[0]), &now[0]["submitted"]), (point, &json!(run)));
    assert_eq!(now[0]["rounds"].as_array().unwrap().len(), 1, "{now:?}");
    // Its agent is gone without an answer: only the human sends it again.
    // The run first goes on from where it was, up to its review.
    service.wait_for_inbox().await;
    wait_for("the point to resume", || async {
        (points(&service, &task).await[0]["state"] == "to_resume").then_some(())
    })
    .await;
    assert_eq!(answers(&env, &run), 1);
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_before_a_review_answer_gives_the_points_back() {
    let env = Env::new();
    std::fs::write(
        env.root.join("orchestrations/fake-flow.yaml"),
        CORRECTED_FLOW,
    )
    .unwrap();
    let service = env.start();
    let (task, run, point) = corrected(&env, &service).await;
    service.crash();
    cut(&env.task_folder(&task).events(), is_sent);
    let folder = env.folder_of(&run);
    cut(&folder.run_events(&run.as_str().into()), |event| {
        event["type"] == "human_answered"
    });

    let service = env.start();
    assert_eq!(points(&service, &task).await[0]["submitted"], Value::Null);
    let request = service.wait_for_inbox().await["request"].clone();
    send_review(&service, &task, &request, point).await;
    assert_eq!(points(&service, &task).await[0]["submitted"], run.as_str());
    assert_eq!(answers(&env, &run), 1);
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn any_id_of_an_edited_point_reaches_it() {
    let env = Env::new();
    let s = start_team(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    add(&s.service, &s.task, "Blue button", None).await;
    let first = id(&points(&s.service, &s.task).await[0]);
    add(&s.service, &s.task, "Green button", Some(first)).await;
    let edited = points(&s.service, &s.task).await[0].clone();
    assert_eq!(id(&edited), first, "{edited}");
    let second: u64 = edited["item"]["aliases"][0]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    // The human edits it by its second id.
    add(&s.service, &s.task, "Red button", Some(second)).await;
    let now = points(&s.service, &s.task).await;
    assert_eq!(now.len(), 1, "{now:?}");
    assert_eq!(
        (id(&now[0]), &now[0]["text"]),
        (first, &json!("Red button"))
    );

    let (status, error) = launch(&s.service, &s.task, &[first, second]).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{error}");

    // It is not the business of an agent that was not given it.
    let one = json!({ "name": "task-points", "item": first.to_string() });
    lead.refused("read_document", one).await;
    let path = format!("/tasks/{}/points/send", s.task);
    s.service.post(&path, json!({ "ids": [second] })).await;
    wait_for("the point", || async { lead.prompts().get(1).cloned() }).await;

    // An agent that knows it by either id.
    for known in [first, second] {
        let one = json!({ "name": "task-points", "item": known.to_string() });
        let one = lead.ok("read_document", one).await.to_string();
        assert!(one.contains("Red button"), "{one}");
    }
    let doing = json!({ "item": format!("task-points#{second}"), "status": "doing" });
    lead.ok("update_item", doing).await;
    let now = points(&s.service, &s.task).await;
    assert_eq!(now[0]["item"]["status"], "doing", "{now:?}");
    s.service.shutdown();
}
