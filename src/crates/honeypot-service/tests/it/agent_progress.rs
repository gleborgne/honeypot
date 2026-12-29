//! A single agent's plan is scoped to the user's request and shows the steps' results.

use serde_json::{Value, json};

use crate::common::*;
use crate::documents::{Setup, start_with};

async fn progress(s: &Setup) -> Value {
    s.service
        .get(&format!("/executions/{}/agents", s.run))
        .await["agents"][0]["progress"]
        .clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_follow_up_has_its_own_plan_and_keeps_each_result() {
    let env = Env::new();
    let s = start_with(&env, "agent:lead").await;
    let lead = s.puppets.wait("lead", 0).await;
    let messages = format!("/executions/{}/sessions/lead-1/messages", s.run);
    let task = format!("/tasks/{}", s.task);

    lead.ok(
        "report_progress",
        json!({
            "current": 1, "steps": ["Inspect the logs", "Run the suite"]
        }),
    )
    .await;
    s.service
        .post(&messages, json!({ "text": "Also check the debug logs." }))
        .await;
    wait_for("the mid-turn message", || async {
        (lead.prompts().len() == 2).then_some(())
    })
    .await;
    assert_eq!(progress(&s).await["step"], "Inspect the logs");

    lead.ok(
        "report_progress",
        json!({
            "current": 2, "result": "Found the missing entry."
        }),
    )
    .await;
    lead.ok(
        "report_progress",
        json!({
            "current": 2, "result": "246 tests passed.\nNo failures."
        }),
    )
    .await;
    let before = progress(&s).await;
    assert_eq!(
        before["steps"][0]["result"], "Found the missing entry.",
        "{before}"
    );
    assert_eq!(
        before["steps"][1]["result"],
        "246 tests passed. No failures."
    );
    assert_eq!(before["steps"][1]["status"], "in_progress");

    lead.end_turn();
    s.service.wait_for_inbox().await;
    let after = progress(&s).await;
    assert_eq!(after["finished"], true, "{after}");
    assert_eq!(after["steps"][1]["status"], "completed");
    assert_eq!(s.service.get(&task).await["progress"]["done"], 2);

    s.service
        .post(&messages, json!({ "text": "Fix the log entry." }))
        .await;
    let resumed = s.puppets.wait("lead", 1).await;
    assert!(progress(&s).await.is_null());
    assert!(s.service.get(&task).await["progress"].is_null());
    resumed
        .ok(
            "report_progress",
            json!({ "current": 1, "steps": ["Fix the log entry"] }),
        )
        .await;
    assert_eq!(progress(&s).await["step"], "Fix the log entry");
    assert_eq!(s.service.get(&task).await["progress"]["total"], 1);
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_plan_stays_open_while_a_child_is_still_at_work() {
    let env = Env::new();
    let s = start_with(&env, "team").await;
    let lead = s.puppets.wait("lead", 0).await;
    lead.ok(
        "report_progress",
        json!({ "current": 1, "steps": ["Check the report"] }),
    )
    .await;
    lead.ok(
        "spawn_agent",
        json!({ "profile": "fake-analyst", "task": "Check the results." }),
    )
    .await;
    s.puppets.wait("fake-analyst", 0).await;
    lead.answers("Waiting for the review.");
    let agents = format!("/executions/{}/agents", s.run);
    let waiting = wait_for("the agent asleep", || async {
        let lead = s.service.get(&agents).await["agents"][0].clone();
        (lead["status"] == "asleep").then_some(lead)
    })
    .await;
    assert_eq!(
        waiting["progress"]["steps"][0]["status"], "in_progress",
        "{waiting}"
    );
    s.service.shutdown();
}
