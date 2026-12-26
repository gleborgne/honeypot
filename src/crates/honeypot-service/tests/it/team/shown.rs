//! A screen shows a plan, a review or a failure, and the task moves on before the human answers:
//! what they decide is about what they saw, or nothing happens.

use super::*;
use crate::points::{add, cut, id, points};
use crate::points_sending::{point, send, wait_state};

/// Answers the review `run` waits for, for the code of now.
async fn approve(s: &Setup, run: &str) {
    let review = s.service.get(&format!("/executions/{run}/review")).await;
    let request = review["request"].as_str().unwrap();
    let route = format!("/executions/{run}/requests/{request}/answer");
    let body = json!({ "kind": "approve", "seen": review["revision"], "open": "accept" });
    s.service.post(&route, body).await;
    s.service.wait_for_status(run, "succeeded").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_team_never_answers_the_review_of_another_run() {
    let env = Env::new();
    let s = planned(&env).await;
    approve(&s, &s.run).await;
    assert_ne!(offer(&s).await, Value::Null, "nobody works");

    let route = format!("/projects/{PROJECT}/tasks/{}/executions", s.task);
    let body = json!({ "orchestration": "agent:lead" });
    let other = s.service.post(&route, body).await;
    let other = other["id"].as_str().unwrap().to_owned();
    s.puppets.wait("lead", 1).await.end_turn();
    s.service.wait_for_status(&other, "waiting_review").await;
    assert_eq!(offer(&s).await, Value::Null, "its review comes first");
    let start = json!({ "start": true });
    assert_eq!(
        refused(&s, "team-proposal", start).await,
        "no_team_proposal"
    );
    let still = s.service.get(&format!("/executions/{other}")).await;
    assert_eq!(still["status"], "waiting_review", "{still}");
    approve(&s, &other).await;
    assert_ne!(offer(&s).await, Value::Null, "offered again");
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_team_starts_for_the_plan_that_was_shown() {
    let env = Env::new();
    let s = launch(&env, json!({ "orchestration": "agent:lead" })).await;
    let lead = s.puppets.wait("lead", 0).await;
    lead.ok("publish_document", plan("service.txt")).await;
    // Another plan, at the same version.
    let mut other = plan("service.txt");
    other["name"] = json!("other");
    lead.ok("publish_document", other).await;
    lead.end_turn();
    s.service.wait_for_status(&s.run, "waiting_review").await;
    let proposal = offer(&s).await;
    assert_eq!(proposal["document"], "other", "{proposal}");
    assert_eq!(proposal["version"], 1, "{proposal}");

    let shown = |name: &str| json!({ "start": true, "document": name, "version": 1 });
    let code = refused(&s, "team-proposal", shown("plan")).await;
    assert_eq!(code, "team_plan_changed");
    assert_eq!(s.puppets.count("lead"), 1, "nothing started");
    let (status, run) = answer(&s, shown("other")).await;
    assert_eq!(status, StatusCode::CREATED, "{run}");
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_team_waits_for_the_files_changed_by_hand() {
    let env = Env::new();
    let s = planned(&env).await;
    std::fs::write(env.worktree_of(&s.run).join("mine.txt"), "mine\n").unwrap();
    for start in [true, false] {
        let body = json!({ "start": start });
        assert_eq!(refused(&s, "team-proposal", body).await, "hand_edits");
    }
    assert_eq!(s.puppets.count("lead"), 1, "nothing started");
    assert_ne!(offer(&s).await, Value::Null, "nor is it answered");
    approve(&s, &s.run).await;
    started(&s).await;
    s.service.shutdown();
}

/// A phone shows the code that waits with the plan: it answers for that one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_phone_starts_a_team_for_the_code_it_showed() {
    let env = Env::new();
    let s = planned(&env).await;
    let phone = json!({ "id": "d1", "name": "Pixel" });
    for start in [true, false] {
        for seen in [Value::Null, json!("before")] {
            let body = json!({ "start": start, "seen": seen, "device": phone });
            assert_eq!(refused(&s, "team-proposal", body).await, "code_changed");
        }
    }
    assert_eq!(s.puppets.count("lead"), 1, "nothing started");
    assert_ne!(offer(&s).await, Value::Null, "nor is it answered");

    let review = format!("/executions/{}/review", s.run);
    let revision = s.service.get(&review).await["revision"].clone();
    assert!(revision.is_string(), "{revision}");
    let body = json!({ "start": true, "seen": revision, "device": phone });
    let (status, run) = answer(&s, body).await;
    assert_eq!(status, StatusCode::CREATED, "{run}");
    // The phone also answered the review of the plan.
    s.service.wait_for_status(&s.run, "succeeded").await;
    s.service.shutdown();
}

/// The review of the plan is answered as from its own screen.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_team_leaves_no_point_of_the_plan_behind() {
    let env = Env::new();
    let s = launch(&env, json!({ "orchestration": "agent:lead" })).await;
    let lead = s.puppets.wait("lead", 0).await;
    for text in ["Compare", "Estimate"] {
        add(&s.service, &s.task, text, None).await;
    }
    let ids: Vec<u64> = points(&s.service, &s.task).await.iter().map(id).collect();
    send(&s, &ids).await;
    for id in &ids {
        wait_state(&s, *id, "doing").await;
    }
    lead.ok("publish_document", plan("service.txt")).await;
    let done = |id: u64| update(&format!("task-points#{id}"), "done", "Done.");
    lead.ok("update_item", done(ids[0])).await;
    lead.end_turn();
    s.service.wait_for_status(&s.run, "waiting_review").await;

    let start = json!({ "start": true });
    assert_eq!(refused(&s, "team-proposal", start).await, "open_points");
    assert_eq!(s.puppets.count("lead"), 1, "nothing started");
    let judge = format!("/tasks/{}/points/{}/drop", s.task, ids[1]);
    s.service.post(&judge, json!({})).await;
    started(&s).await;
    wait_for("the review of the plan", || async {
        (point(&s, ids[0]).await["state"] == "good").then_some(())
    })
    .await;
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_choice_is_about_the_failure_that_was_shown() {
    let env = Env::new();
    let s = planned(&env).await;
    let crew = started(&s).await;
    let before = s.puppets.count("lead");
    crew.supervisor.fails("The tool stopped");
    crew.service.fails("The test database does not answer");
    let service = down(&s, Some("Service")).await;
    let supervisor = down(&s, None).await;
    let route = format!("team/{}", service["id"].as_str().unwrap());
    let old = json!({ "action": "without_it", "request": supervisor["down"]["request"] });
    assert_eq!(refused(&s, &route, old).await, "agent_not_down");
    let old = json!({ "request": service["down"]["request"] });
    let restart = "team/supervisor/restart";
    assert_eq!(refused(&s, restart, old).await, "agent_not_down");
    assert_eq!(s.puppets.count("lead"), before, "nobody starts");

    let shown = json!({ "request": supervisor["down"]["request"] });
    post(&s, restart, shown).await;
    let shown = json!({ "action": "without_it", "request": service["down"]["request"] });
    post(&s, &route, shown).await;
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_leaves_no_item_to_an_agent_that_is_gone() {
    let env = Env::new();
    let mut s = planned(&env).await;
    let crew = started(&s).await;
    crew.service.fails("The test database does not answer");
    let gone = down(&s, Some("Service")).await;
    let route = format!("team/{}", gone["id"].as_str().unwrap());
    post(&s, &route, json!({ "action": "without_it" })).await;
    let plan = format!("{}/plan", s.documents);
    wait_for("the items left", || async {
        let plan = s.service.get(&plan).await;
        (plan["items"][2]["status"] == "dropped").then_some(())
    })
    .await;
    s.service.crash();
    // Between the two items of the agent.
    cut(&env.task_folder(&s.task).events(), |event| {
        event["type"] == "item_updated" && event["item"] == "3" && event["status"] == "dropped"
    });

    s.service = again(&env, &s.puppets);
    let items = s.service.get(&plan).await["items"].clone();
    assert_eq!(items[1]["status"], "dropped", "{items}");
    assert_eq!(items[2]["status"], "dropped", "{items}");
    assert_ne!(items[3]["status"], "dropped", "{items}");

    // The human wants it after all: no restart decides it again.
    let item = format!("{plan}/items/3");
    s.service.post(&item, json!({ "status": "todo" })).await;
    s.service.crash();
    s.service = again(&env, &s.puppets);
    let items = s.service.get(&plan).await["items"].clone();
    assert_eq!(items[2]["status"], "todo", "{items}");
    s.service.shutdown();
}
