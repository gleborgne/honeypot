//! An update of HoneyPot: the agents end their turn, the service restarts, the runs go on.

use std::sync::Arc;

use crate::common::puppet::{Puppet, Puppets};
use crate::common::*;
use honeypot_core::HarnessKind;
use honeypot_engine::HarnessRegistry;
use honeypot_service::HarnessSetup;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

const AGENT: &str = "fake-analyst";
const HOLD: &str = "/update-hold";

fn start(env: &Env, puppets: &Puppets) -> Running {
    let mut registry = HarnessRegistry::new();
    registry.register(HarnessKind::Fake, Arc::new(puppets.clone()));
    let mut config = env.config();
    config.harnesses = HarnessSetup::Custom(registry);
    Running::start(config)
}

/// A run whose agent works, and the work held.
async fn held(service: &Running, puppets: &Puppets, resume: bool) -> (String, Puppet) {
    let task = service.new_task("Old format").await;
    let execution = service.run(&task).await;
    let agent = puppets.wait(AGENT, 0).await;
    let view = service.post(HOLD, json!({ "resume": resume })).await;
    assert_eq!(view["held"], true, "{view}");
    assert_eq!(view["ready"], false, "{view}");
    let run = &view["runs"][0];
    assert_eq!(run["title"], "Old format");
    assert_eq!(run["agents"][0]["state"], "working");
    assert!(run["agents"][0]["since"].is_string(), "{view}");
    (execution, agent)
}

async fn ready(service: &Running) -> Value {
    wait_for("nobody works any more", || async {
        let view = service.get(HOLD).await;
        (view["ready"] == true).then_some(view)
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_goes_on_by_itself_after_the_update() {
    let (env, puppets) = (Env::new(), Puppets::default());
    let service = start(&env, &puppets);
    let (execution, agent) = held(&service, &puppets, true).await;
    agent
        .ok(
            "write_artifact",
            json!({ "name": "plan.md", "content": "1. Go" }),
        )
        .await;
    agent.end_turn();
    ready(&service).await;
    assert_eq!(service.get("/inbox").await["items"], json!([]), "held");
    service.shutdown();

    let service = start(&env, &puppets);
    let view = service.get(HOLD).await;
    assert_eq!(view["held"], false);
    assert_eq!(view["last"]["resumed"], 1, "{view}");
    assert_eq!(view["last"]["stopped"], json!([]));
    service.wait_for_status(&execution, "waiting_review").await;
    assert_eq!(puppets.count(AGENT), 1, "its work was done");

    // It waits for the human: that is what the next update says.
    service.post(HOLD, json!({ "resume": true })).await;
    ready(&service).await;
    service.shutdown();
    let service = start(&env, &puppets);
    let last = service.get(HOLD).await["last"].clone();
    assert_eq!(last["resumed"], 0, "{last}");
    assert_eq!(last["waiting"][0]["title"], "Old format");
    service.shutdown();
    // An ordinary start has nothing to say.
    let service = start(&env, &puppets);
    assert!(service.get(HOLD).await["last"].is_null());
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_human_can_keep_the_runs_stopped_or_give_the_update_up() {
    let (env, puppets) = (Env::new(), Puppets::default());
    let service = start(&env, &puppets);
    let (execution, agent) = held(&service, &puppets, false).await;
    agent
        .ok(
            "write_artifact",
            json!({ "name": "plan.md", "content": "1. Go" }),
        )
        .await;
    agent.end_turn();
    ready(&service).await;
    let (status, view) = service.call(Method::DELETE, HOLD, None).await;
    assert_eq!((status, &view["held"]), (StatusCode::OK, &json!(false)));
    service.wait_for_status(&execution, "waiting_review").await;

    service.post(HOLD, json!({ "resume": false })).await;
    ready(&service).await;
    service.shutdown();
    let service = start(&env, &puppets);
    let last = service.get(HOLD).await["last"].clone();
    assert_eq!(last["resumed"], 0);
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_cut_again_and_again_waits_for_the_human() {
    let (env, puppets) = (Env::new(), Puppets::default());
    let service = start(&env, &puppets);
    let (execution, _) = held(&service, &puppets, true).await;
    service.shutdown();
    for time in 1..=3 {
        let service = start(&env, &puppets);
        assert_eq!(service.get(HOLD).await["last"]["resumed"], 1, "{time}");
        puppets.wait(AGENT, time).await;
        service.post(HOLD, json!({ "resume": true })).await;
        service.shutdown();
    }
    let service = start(&env, &puppets);
    let last = service.get(HOLD).await["last"].clone();
    assert_eq!(last["stopped"][0]["title"], "Old format", "{last}");
    service.wait_for_status(&execution, "interrupted").await;
    assert_eq!(puppets.count(AGENT), 4);
    // The human starts it again: the count starts again too.
    service
        .post(&format!("/executions/{execution}/resume"), json!({}))
        .await;
    puppets.wait(AGENT, 4).await;
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_ordinary_stop_leaves_the_runs_interrupted() {
    let (env, puppets) = (Env::new(), Puppets::default());
    let service = start(&env, &puppets);
    let (execution, _) = held(&service, &puppets, true).await;
    service.call(Method::DELETE, HOLD, None).await;
    service.shutdown();
    let service = start(&env, &puppets);
    service.wait_for_status(&execution, "interrupted").await;
    assert!(service.get(HOLD).await["last"].is_null());
    service.shutdown();
}
