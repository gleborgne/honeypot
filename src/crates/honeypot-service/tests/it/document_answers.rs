//! The questions of a document: asked by its author, answered by the human, delivered once.

use std::sync::Arc;

use crate::common::puppet::{Puppet, Puppets};
use crate::common::*;
use crate::documents::{Setup, audit, start};
use crate::points::cut;
use honeypot_core::HarnessKind;
use honeypot_engine::HarnessRegistry;
use honeypot_service::HarnessSetup;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

fn questions() -> Value {
    json!([
        {
            "id": "q1", "text": "Remove the old cache?", "why": "Nobody reads it.",
            "options": [{ "id": "yes", "label": "Yes, remove it" }, { "id": "no", "label": "No, keep it" }],
            "recommended": "yes",
        },
        { "id": "q2", "text": "Which budget?" },
    ])
}

fn asking(questions: Value) -> Value {
    let mut document = audit();
    document["questions"] = questions;
    document
}

/// The same service again, with the same agents.
pub fn again(env: &Env, puppets: &Puppets) -> Running {
    let mut config = env.config();
    let mut registry = HarnessRegistry::new();
    registry.register(HarnessKind::Fake, Arc::new(puppets.clone()));
    config.harnesses = HarnessSetup::Custom(registry);
    Running::start(config)
}

async fn answer(s: &Setup, id: &str, body: Value) -> (StatusCode, Value) {
    let path = format!("{}/audit/questions/{id}/answer", s.documents);
    s.service.call(Method::POST, &path, Some(body)).await
}

async fn answered(s: &Setup, id: &str, body: Value) -> Value {
    let (status, document) = answer(s, id, body).await;
    assert_eq!(status, StatusCode::OK, "{document}");
    find(&document, id)
}

async fn refused(s: &Setup, id: &str, body: Value) -> String {
    let (status, error) = answer(s, id, body).await;
    assert!(status.is_client_error(), "{status} {error}");
    error["error"]["code"].as_str().unwrap().to_owned()
}

fn find(document: &Value, id: &str) -> Value {
    let questions = document["questions"].as_array().unwrap().iter();
    let mut found = questions.filter(|q| q["id"] == id);
    found
        .next()
        .cloned()
        .unwrap_or_else(|| panic!("{document}"))
}

async fn question(s: &Setup, id: &str) -> Value {
    find(&s.service.get(&format!("{}/audit", s.documents)).await, id)
}

async fn wait_state(s: &Setup, id: &str, state: &str) -> Value {
    wait_for(&format!("{id} {state}"), || async {
        let question = question(s, id).await;
        (question["answer"]["state"] == state).then_some(question)
    })
    .await
}

/// The id of the message to the agent that holds `words`.
async fn message_with(s: &Setup, words: &str) -> String {
    let path = format!("/executions/{}/events", s.run);
    let events = s.service.get(&path).await;
    let events = events["events"].as_array().or(events.as_array()).unwrap();
    let message = events.iter().find_map(|e| {
        let is_it = e.to_string().contains(words);
        is_it.then(|| e["id"].as_str().or(e["event"]["id"].as_str()))?
    });
    message.unwrap().to_owned()
}

/// How many times the agent got a text that holds `words`.
pub fn heard(agent: &Puppet, words: &str) -> usize {
    let prompts = agent.prompts();
    prompts.iter().filter(|p| p.contains(words)).count()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_changes_until_the_author_reads_it() {
    let env = Env::no_repo();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    let mut wrong = questions();
    wrong[0]["recommended"] = json!("maybe");
    lead.refused("publish_document", asking(wrong)).await;
    lead.ok("publish_document", asking(questions())).await;

    let document = s.service.get(&format!("{}/audit", s.documents)).await;
    assert_eq!(document["open_questions"], 2, "{document}");
    let q1 = find(&document, "q1");
    assert_eq!(q1["recommended"], "yes");
    assert_eq!(q1["answer"], Value::Null);

    assert_eq!(
        refused(&s, "q9", json!({ "text": "x" })).await,
        "unknown_question"
    );
    for wrong in [
        json!({}),
        json!({ "option": "maybe" }),
        json!({ "option": "yes", "text": "x" }),
        json!({ "text": "  " }),
    ] {
        assert_eq!(refused(&s, "q1", wrong).await, "invalid_answer");
    }

    // Answered, then changed while the author still works.
    let q1 = answered(&s, "q1", json!({ "option": "yes" })).await;
    assert_eq!(q1["answer"]["state"], "waiting", "{q1}");
    assert_eq!(q1["answer"]["to"]["agent"], "lead-1");
    assert_eq!(q1["answer"]["can_change"], true);
    answered(&s, "q1", json!({ "option": "yes" })).await;
    let q1 = answered(&s, "q1", json!({ "option": "no" })).await;
    assert_eq!(q1["answer"]["option"], "no");
    let state = s.service.get(&format!("/executions/{}", s.run)).await;
    let waiting = state["agents"]["lead-1"]["waiting_messages"].as_array();
    assert!(waiting.is_none_or(|w| w.len() == 1), "{state}");

    // The author publishes again: what was answered stays, the other question too.
    let mut again = asking(questions());
    again["content"] = json!("# Audit\n\n## F1 - Slow query\n\nMore.\n");
    lead.ok("publish_document", again).await;
    let mut other = questions();
    other[0]["text"] = json!("Remove the new cache?");
    let error = lead.refused("publish_document", asking(other)).await;
    assert!(error.contains("another id"), "{error}");
    lead.ok("publish_document", audit()).await;
    let document = s.service.get(&format!("{}/audit", s.documents)).await;
    assert_eq!(document["open_questions"], 1, "{document}");
    assert_eq!(find(&document, "q1")["answer"]["option"], "no");
    let all = s.service.get(&format!("/tasks/{}/questions", s.task)).await;
    assert_eq!(all[0]["id"], "q2", "{all}");
    assert_eq!(all[1]["document"], "audit");

    // Read at the end of the turn: once, the last one, and it cannot change any more.
    assert_eq!(heard(&lead, "question `q1`"), 0);
    lead.end_turn();
    let q1 = wait_state(&s, "q1", "delivered").await;
    assert_eq!(q1["answer"]["can_change"], false);
    assert_eq!(heard(&lead, "No, keep it"), 1, "{:?}", lead.prompts());
    assert_eq!(heard(&lead, "Yes, remove it"), 0);
    assert_eq!(
        refused(&s, "q1", json!({ "option": "yes" })).await,
        "answer_delivered"
    );
    // The same answer again changes nothing.
    answered(&s, "q1", json!({ "option": "no" })).await;
    let read = lead.ok("read_document", json!({ "name": "audit" })).await;
    assert!(read.to_string().contains("No, keep it"), "{read}");
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_that_answers_is_not_rewritten_but_taken_back() {
    let env = Env::no_repo();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    lead.ok("publish_document", asking(questions())).await;
    answered(&s, "q2", json!({ "text": "Two days" })).await;

    let message = message_with(&s, "Two days").await;
    let path = format!("/executions/{}/sessions/lead-1/messages/{}", s.run, message);
    let body = Some(json!({ "text": "Three days" }));
    let (status, error) = s.service.call(Method::PATCH, &path, body).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "answer_message");

    let (status, error) = s.service.call(Method::DELETE, &path, None).await;
    assert!(status.is_success(), "{error}");
    let q2 = wait_state(&s, "q2", "removed").await;
    assert_eq!(q2["answer"]["can_change"], true);
    // The same words are sent again only because the human says so.
    let q2 = answered(&s, "q2", json!({ "text": "Two days" })).await;
    assert_eq!(q2["answer"]["state"], "waiting", "{q2}");
    lead.end_turn();
    wait_state(&s, "q2", "delivered").await;
    assert_eq!(heard(&lead, "Two days"), 1);
    s.service.shutdown();
}

/// The service dies after the message was left and before the task knows it: the run says so.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_never_sends_an_answer_twice() {
    let env = Env::no_repo();
    let mut s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    lead.ok("publish_document", asking(questions())).await;
    answered(&s, "q1", json!({ "option": "no" })).await;
    s.service.crash();

    let journal = env.task_folder(&s.task).events();
    let text = std::fs::read_to_string(&journal).unwrap();
    let kept: Vec<&str> = text
        .lines()
        .filter(|line| !line.contains("document_answer_delivery"))
        .collect();
    assert_eq!(kept.len() + 1, text.lines().count(), "{text}");
    std::fs::write(&journal, kept.join("\n") + "\n").unwrap();

    s.service = again(&env, &s.puppets);
    let q1 = question(&s, "q1").await;
    assert_eq!(q1["answer"]["state"], "waiting", "{q1}");
    assert_eq!(q1["answer"]["to"]["agent"], "lead-1");
    // Changed while nobody works.
    let q1 = answered(&s, "q1", json!({ "option": "yes" })).await;
    assert_eq!(q1["answer"]["state"], "kept", "{q1}");

    s.service
        .post(&format!("/executions/{}/resume", s.run), json!({}))
        .await;
    let lead = s.puppets.wait("lead", 1).await;
    wait_state(&s, "q1", "waiting").await;
    lead.end_turn();
    wait_state(&s, "q1", "delivered").await;
    assert_eq!(heard(&lead, "Yes, remove it"), 1, "{:?}", lead.prompts());
    assert_eq!(heard(&lead, "No, keep it"), 0, "{:?}", lead.prompts());
    s.service.shutdown();
}

/// The service dies while an answer goes from an agent that left to the next one: before the next
/// one gets it, or before the task knows it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_never_loses_an_answer_that_changes_hands() {
    for given in [false, true] {
        let env = Env::no_repo();
        let mut s = start(&env).await;
        let lead = s.puppets.wait("lead", 0).await;
        lead.ok("publish_document", asking(questions())).await;
        answered(&s, "q1", json!({ "option": "no" })).await;
        let cancel = format!("/executions/{}/cancel", s.run);
        s.service.post(&cancel, json!({})).await;
        s.service.wait_for_status(&s.run, "cancelled").await;
        let next = s
            .service
            .post(
                &format!("/projects/{PROJECT}/tasks/{}/executions", s.task),
                json!({ "orchestration": "team" }),
            )
            .await;
        let next = next["id"].as_str().unwrap().to_owned();
        s.puppets.wait("lead", 1).await;
        wait_for("the next agent to have it", || async {
            let q1 = question(&s, "q1").await;
            (q1["answer"]["to"]["execution"] == next.as_str()).then_some(())
        })
        .await;
        s.service.crash();
        let folder = env.task_folder(&s.task);
        cut(&folder.events(), |event| {
            event["type"] == "document_answer_delivery" && event["to"]["execution"] == next.as_str()
        });
        if !given {
            let run = folder.run_events(&next.as_str().into());
            cut(&run, |event| event["type"] == "human_message");
        }

        s.service = again(&env, &s.puppets);
        let state = if given { "waiting" } else { "kept" };
        let q1 = question(&s, "q1").await;
        assert_eq!(q1["answer"]["state"], state, "{q1}");
        let resume = format!("/executions/{next}/resume");
        s.service.post(&resume, json!({})).await;
        let last = s.puppets.wait("lead", 2).await;
        if !given {
            // Given before the stop, it is in the first words of the agent that comes back.
            wait_state(&s, "q1", "waiting").await;
            last.end_turn();
        }
        wait_state(&s, "q1", "delivered").await;
        assert_eq!(heard(&last, "No, keep it"), 1, "{:?}", last.prompts());
        s.service.shutdown();
    }
}

/// An answer goes to the question the human read, or nowhere.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_never_goes_to_a_question_that_changed() {
    let env = Env::no_repo();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    lead.ok("publish_document", asking(questions())).await;
    let seen = question(&s, "q1").await["mark"].clone();
    assert!(seen.is_string(), "{seen}");
    let all = s.service.get(&format!("/tasks/{}/questions", s.task)).await;
    assert_eq!(all[0]["mark"], seen, "{all}");

    let mut other = questions();
    other[0]["text"] = json!("Keep the old cache?");
    lead.ok("publish_document", asking(other)).await;
    let body = json!({ "option": "yes", "mark": seen });
    assert_eq!(refused(&s, "q1", body).await, "question_changed");
    let q1 = question(&s, "q1").await;
    assert_eq!(q1["answer"], Value::Null, "{q1}");
    let q1 = answered(&s, "q1", json!({ "option": "yes", "mark": q1["mark"] })).await;
    assert_eq!(q1["answer"]["option"], "yes");
    // Without a mark, as before.
    answered(&s, "q2", json!({ "text": "Two days" })).await;

    s.service.shutdown();
}

/// Published while the answer arrives: what was accepted is there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_that_was_accepted_is_kept_whatever_is_published() {
    let env = Env::no_repo();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    for turn in 0..30 {
        let id = format!("r{turn}");
        let mut asked = questions();
        asked[1]["id"] = json!(id);
        asked.as_array_mut().unwrap().remove(0);
        lead.ok("publish_document", asking(asked)).await;
        let (reply, _) = tokio::join!(
            answer(&s, &id, json!({ "text": "Two days" })),
            lead.tool("publish_document", audit()),
        );
        let (status, document) = reply;
        if status.is_success() {
            assert_eq!(find(&document, &id)["answer"]["text"], "Two days");
        } else {
            let code = document["error"]["code"].as_str().unwrap();
            assert!(
                ["question_changed", "unknown_question"].contains(&code),
                "{code}"
            );
        }
    }
    s.service.shutdown();
}

/// The task is done again only when the human says so: the screens read `glance.resumed_at`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_finished_task_remembers_that_an_agent_took_it_up_again() {
    let env = Env::no_repo();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    lead.ok("complete_step", json!({ "summary": "All good." }))
        .await;
    lead.end_turn();
    s.service.wait_for_status(&s.run, "succeeded").await;
    let task = format!("/tasks/{}", s.task);
    let card = s.service.get(&task).await;
    assert_eq!(card["column"], "done");
    assert_eq!(card["glance"].get("resumed_at"), None, "{card}");

    let messages = format!("/executions/{}/sessions/lead-1/messages", s.run);
    s.service
        .post(&messages, json!({ "text": "One more" }))
        .await;
    let again = s.puppets.wait("lead", 1).await;
    again.end_turn();
    wait_for("the task done again, and known as taken up", || async {
        let card = s.service.get(&task).await;
        (card["column"] == "done" && card["glance"]["resumed_at"].is_string()).then_some(())
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_nobody_can_take_waits_for_the_next_agent() {
    let env = Env::no_repo();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    lead.ok("publish_document", asking(questions())).await;
    lead.ok("complete_step", json!({ "summary": "All good." }))
        .await;
    lead.end_turn();
    s.service.wait_for_status(&s.run, "succeeded").await;
    let q2 = answered(&s, "q2", json!({ "text": "Two days" })).await;
    assert_eq!(q2["answer"]["state"], "kept", "{q2}");
    assert_eq!(heard(&lead, "Two days"), 0);

    s.service
        .post(
            &format!("/projects/{PROJECT}/tasks/{}/executions", s.task),
            json!({ "orchestration": "team" }),
        )
        .await;
    let next = s.puppets.wait("lead", 1).await;
    wait_state(&s, "q2", "waiting").await;
    next.end_turn();
    wait_state(&s, "q2", "delivered").await;
    assert_eq!(heard(&next, "Two days"), 1, "{:?}", next.prompts());
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_in_the_conversation_ends_the_question_until_the_author_asks_again() {
    let env = Env::no_repo();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    lead.ok("publish_document", asking(questions())).await;
    let open = || async {
        let document = s.service.get(&format!("{}/audit", s.documents)).await;
        document["open_questions"].as_u64().unwrap()
    };
    let service = &s.service;
    let say = |text: &'static str| {
        let to = json!({ "execution": s.run, "agent": "lead-1" });
        let body = json!({ "to": to, "text": text, "hold": true });
        let path = format!("/tasks/{}/messages", s.task);
        async move { service.call(Method::POST, &path, Some(body)).await }
    };
    assert_eq!(open().await, 2);
    let (status, sent) = say("Yes, remove it, 200 ms").await;
    assert_eq!(status, StatusCode::CREATED, "{sent}");
    assert_eq!(open().await, 0);
    let q1 = question(&s, "q1").await;
    assert_eq!(q1["answer"], Value::Null);
    assert_eq!(q1["talk"]["with"]["agent"], "lead-1", "{q1}");

    // The author publishes before it reads the message: it does not know, nobody is asked again.
    let mut again = asking(questions());
    again["content"] = json!("# Audit\n\n## F1 - Slow query\n\nMore.\n");
    lead.ok("publish_document", again).await;
    assert_eq!(open().await, 0);

    // Taken back before it was read: the questions are asked again.
    let id = message_with(&s, "Yes, remove it, 200 ms").await;
    let path = format!("/executions/{}/sessions/lead-1/messages/{id}", s.run);
    let (status, _) = s.service.call(Method::DELETE, &path, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(open().await, 2);

    // Answering one on its card does not end the other.
    answered(&s, "q1", json!({ "option": "yes" })).await;
    assert_eq!(open().await, 1);
}

async fn send_all(s: &Setup, answers: Value) -> (StatusCode, Value) {
    let path = format!("/tasks/{}/answers", s.task);
    let body = Some(json!({ "answers": answers }));
    s.service.call(Method::POST, &path, body).await
}

/// The author finishes its work, with the two questions still open.
async fn finished(s: &Setup) {
    let lead = s.puppets.wait("lead", 0).await;
    lead.ok("publish_document", asking(questions())).await;
    lead.ok("complete_step", json!({ "summary": "All good." }))
        .await;
    lead.end_turn();
    s.service.wait_for_status(&s.run, "succeeded").await;
}

/// The human says "go": nobody works, so the author comes back, and reads them all at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn answers_sent_together_wake_the_author_up_with_one_message() {
    let env = Env::no_repo();
    let s = start(&env).await;
    finished(&s).await;
    // Given alone before: nobody has it.
    let q1 = answered(&s, "q1", json!({ "option": "no" })).await;
    assert_eq!(q1["answer"]["state"], "kept", "{q1}");

    // One that is refused holds the others back.
    let wrong = json!([
        { "document": "audit", "question": "q2", "text": "Two days" },
        { "document": "audit", "question": "q1", "option": "yes", "mark": "old" },
    ]);
    let (status, error) = send_all(&s, wrong).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "question_changed");
    assert_eq!(question(&s, "q2").await["answer"], Value::Null);

    let all = json!([{ "document": "audit", "question": "q2", "text": "Two days" }]);
    let (status, error) = send_all(&s, all.clone()).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{error}");
    let lead = s.puppets.wait("lead", 1).await;
    wait_state(&s, "q1", "delivered").await;
    wait_state(&s, "q2", "delivered").await;
    let prompts = lead.prompts();
    let both = |p: &&String| p.contains("No, keep it") && p.contains("Two days");
    assert_eq!(prompts.iter().filter(both).count(), 1, "{prompts:?}");
    assert_eq!(heard(&lead, "Two days"), 1);

    // The phone lost the answer of the PC, and sends again.
    let (status, error) = send_all(&s, all).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{error}");
    lead.end_turn();
    s.service.wait_for_status(&s.run, "succeeded").await;
    assert_eq!(heard(&lead, "Two days"), 1, "{:?}", lead.prompts());
    s.service.shutdown();
}

/// What was kept leaves in one message too when the human writes instead.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn answers_kept_for_an_agent_reach_it_in_one_message() {
    let env = Env::no_repo();
    let s = start(&env).await;
    finished(&s).await;
    answered(&s, "q1", json!({ "option": "no" })).await;
    answered(&s, "q2", json!({ "text": "Two days" })).await;
    let messages = format!("/executions/{}/sessions/lead-1/messages", s.run);
    s.service.post(&messages, json!({ "text": "Go on" })).await;
    let lead = s.puppets.wait("lead", 1).await;
    wait_state(&s, "q1", "waiting").await;
    wait_state(&s, "q2", "waiting").await;
    lead.end_turn();
    wait_state(&s, "q2", "delivered").await;
    let prompts = lead.prompts();
    let both = |p: &&String| p.contains("No, keep it") && p.contains("Two days");
    assert_eq!(prompts.iter().filter(both).count(), 1, "{prompts:?}");
    assert_eq!(heard(&lead, "Two days"), 1);
    s.service.shutdown();
}

/// Two answers share a message: another choice for one of them takes nothing from the other.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_that_changes_leaves_the_others_of_its_message() {
    let env = Env::no_repo();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    lead.ok("publish_document", asking(questions())).await;
    let all = json!([
        { "document": "audit", "question": "q1", "option": "yes" },
        { "document": "audit", "question": "q2", "text": "Two days" },
    ]);
    let (status, error) = send_all(&s, all).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{error}");
    wait_state(&s, "q2", "waiting").await;
    let q1 = answered(&s, "q1", json!({ "option": "no" })).await;
    assert_eq!(q1["answer"]["state"], "waiting", "{q1}");
    let q2 = question(&s, "q2").await;
    assert_eq!(q2["answer"]["state"], "waiting", "{q2}");
    lead.end_turn();
    wait_state(&s, "q1", "delivered").await;
    wait_state(&s, "q2", "delivered").await;
    assert_eq!(heard(&lead, "No, keep it"), 1, "{:?}", lead.prompts());
    assert_eq!(heard(&lead, "Two days"), 1);
    assert_eq!(heard(&lead, "Yes, remove it"), 0);
    s.service.shutdown();
}
