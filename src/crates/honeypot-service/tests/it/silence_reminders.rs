//! The reminder of a silent agent ends the answer of a HoneyPot tool when one is called soon,
//! and is not given at all when its work advanced.

use crate::common::puppet::Puppet;
use crate::common::*;
use crate::documents::{Setup, audit, start_with, update};
use serde_json::{Value, json};

/// Waits until the lead's `actions` calls are journaled.
async fn actions(s: &Setup, count: u64) -> Value {
    let path = format!("/executions/{}/agents", s.run);
    wait_for("its actions", || async {
        let tracking = s.service.get(&path).await["agents"][0]["pulse"]["tracking"].clone();
        (tracking["actions"].as_u64()? >= count).then_some(tracking)
    })
    .await
}

/// The reminder joined to the answer of a tool that gives no news, when there is one.
async fn joined(agent: &Puppet) -> Option<String> {
    let blocks = agent.blocks("read_notes", json!({})).await;
    blocks.get(1).cloned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_next_honeypot_tool_carries_the_reminder_once() {
    let env = Env::no_repo();
    let s = start_with(&env, "agent:lead").await;
    let lead = s.puppets.wait("lead", 0).await;
    lead.works("Read", 0..15);
    // The call after the fifteenth says its result was handled.
    lead.works("Read", 15..16);
    actions(&s, 16).await;
    let reminder = wait_for("the reminder", || joined(&lead)).await;
    assert!(reminder.contains("15 actions"), "{reminder}");
    assert_eq!(joined(&lead).await, None, "said once");

    lead.works("Read", 16..24);
    let count = actions(&s, 24).await;
    assert_eq!(count["reminders"], 1, "{count}");
    assert_eq!(
        lead.prompts().len(),
        1,
        "no message too: {:?}",
        lead.prompts()
    );
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_follow_up_needs_as_much_work_as_a_first_turn_to_trigger_a_reminder() {
    let env = Env::no_repo();
    let s = start_with(&env, "agent:lead").await;
    let lead = s.puppets.wait("lead", 0).await;
    lead.answers("First answer.");
    s.service.wait_for_status(&s.run, "waiting_review").await;

    let messages = format!("/executions/{}/sessions/lead-1/messages", s.run);
    s.service
        .post(&messages, json!({ "text": "Check the page." }))
        .await;
    let resumed = s.puppets.wait("lead", 1).await;
    resumed.works("Read", 0..14);
    actions(&s, 14).await;
    assert_eq!(joined(&resumed).await, None);

    resumed.works("Read", 14..16);
    let reminder = wait_for("the reminder in the follow-up", || joined(&resumed)).await;
    assert!(reminder.contains("15 actions"), "{reminder}");
    assert_eq!(actions(&s, 16).await["reminders"], 1);
    resumed.end_turn();
    s.service.wait_for_status(&s.run, "waiting_review").await;
    s.service
        .post(&messages, json!({ "text": "Which page?" }))
        .await;
    let short = s.puppets.wait("lead", 2).await;
    short.works("Read", 0..1);
    short.answers("The home page.");
    s.service.wait_for_status(&s.run, "waiting_review").await;
    assert_eq!(short.prompts().len(), 1);
    assert_eq!(actions(&s, 17).await["reminders"], 1);
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn news_given_in_time_drop_the_reminder() {
    let env = Env::no_repo();
    let s = start_with(&env, "agent:lead").await;
    let lead = s.puppets.wait("lead", 0).await;
    lead.ok("publish_document", audit()).await;
    lead.works("Read", 0..16);
    actions(&s, 16).await;
    let answer = lead
        .blocks("update_item", update("audit#F1", "doing", ""))
        .await;
    assert_eq!(answer.len(), 1, "{answer:?}");
    lead.works("mcp__honeypot__update_item", 16..17);
    lead.works("Read", 16..24);
    let count = actions(&s, 24).await;
    assert_eq!(count["reminders"], 0, "{count}");
    assert_eq!(lead.prompts().len(), 1, "{:?}", lead.prompts());
    assert_eq!(joined(&lead).await, None);
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_whose_work_advances_is_not_reminded() {
    let env = Env::no_repo();
    let s = start_with(&env, "team").await;
    let lead = s.puppets.wait("lead", 0).await;
    lead.ok("publish_document", audit()).await;
    let task = json!({ "profile": "fake-analyst", "task": "Fix it." });
    lead.ok("spawn_agent", task).await;
    let dev = s.puppets.wait("fake-analyst", 0).await;
    lead.works("Read", 0..5);
    actions(&s, 5).await;
    dev.ok(
        "update_items",
        json!({ "items": [{ "id": "audit#F2", "status": "doing" }] }),
    )
    .await;
    lead.works("Read", 5..20);
    actions(&s, 20).await;
    assert_eq!(joined(&lead).await, None, "the plan advanced");
    assert_eq!(lead.prompts().len(), 1, "{:?}", lead.prompts());

    // Nothing advances any more: it is asked.
    lead.works("Read", 20..40);
    let prompts = wait_for("a reminder", || async {
        let prompts = lead.prompts();
        (prompts.len() > 1).then_some(prompts)
    })
    .await;
    assert!(prompts[1].contains("HoneyPot"), "{}", prompts[1]);
    s.service.shutdown();
}
