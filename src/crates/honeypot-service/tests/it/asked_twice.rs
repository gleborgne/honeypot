//! One question asked by a document and by its agent in the conversation: one answer settles both,
//! wherever it is given, and the agent has it once.

use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

use crate::common::puppet::Puppet;
use crate::common::*;
use crate::document_answers::{again, heard};
use crate::documents::{Setup, audit, start};
use crate::points::cut;

struct Asked {
    s: Setup,
    lead: Puppet,
    /// The request of the conversation.
    request: String,
    /// What the agent gets as the answer to its call.
    told: tokio::task::JoinHandle<Value>,
}

fn document() -> Value {
    let mut document = audit();
    document["questions"] = json!([{
        "id": "q1", "text": "Remove the old cache?",
        "options": [{ "id": "yes", "label": "Yes, remove it" }, { "id": "no", "label": "No, keep it" }],
    }]);
    document
}

fn ask(lead: &Puppet) -> tokio::task::JoinHandle<Value> {
    let lead = lead.clone();
    let question = json!({ "question": "remove the old  cache\nNobody reads it." });
    tokio::spawn(async move { lead.ok("ask_human", question).await })
}

async fn asked(env: &Env) -> Asked {
    let s = start(env).await;
    let lead = s.puppets.wait("lead", 0).await;
    lead.ok("publish_document", document()).await;
    let told = ask(&lead);
    let item = s.service.wait_for_inbox().await;
    let request = item["request"].as_str().unwrap().to_owned();
    Asked {
        s,
        lead,
        request,
        told,
    }
}

impl Asked {
    async fn in_document(&self, body: Value) -> (StatusCode, Value) {
        let path = format!("{}/audit/questions/q1/answer", self.s.documents);
        self.s.service.call(Method::POST, &path, Some(body)).await
    }

    async fn in_conversation(&self, text: &str) -> (StatusCode, Value) {
        let path = format!("/inbox/{}/answer", self.request);
        let body = json!({
            "kind": "reply", "text": text,
            "device": { "id": "d1", "name": "Pixel" },
        });
        self.s.service.call(Method::POST, &path, Some(body)).await
    }

    async fn question(&self) -> Value {
        let path = format!("{}/audit", self.s.documents);
        self.s.service.get(&path).await["questions"][0].clone()
    }

    async fn delivered(&self) -> Value {
        wait_for("the document to be settled", || async {
            let question = self.question().await;
            (question["answer"]["state"] == "delivered").then_some(question)
        })
        .await
    }

    /// The agent got the answer from its call, and nothing at the end of its turn.
    async fn hears_it_once(self, words: &str) {
        let told = self.told.await.unwrap().to_string();
        assert!(told.contains(words), "{told}");
        self.lead.end_turn();
        // The run goes on without another message: it says again what is left to do, at most.
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        assert_eq!(heard(&self.lead, words), 0, "{:?}", self.lead.prompts());
        assert_eq!(heard(&self.lead, "question `q1`"), 0);
        self.s.service.shutdown();
    }
}

fn code(error: &Value) -> &str {
    error["error"]["code"].as_str().unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_answer_of_the_document_settles_the_conversation() {
    let env = Env::no_repo();
    let asked = asked(&env).await;
    let body = json!({ "option": "no", "device": { "id": "d1", "name": "Pixel" } });
    let (status, document) = asked.in_document(body).await;
    assert_eq!(status, StatusCode::OK, "{document}");
    let given = &document["questions"][0]["answer"];
    assert_eq!(given["state"], "delivered", "{document}");
    assert_eq!(given["to"]["agent"], "lead-1");
    assert_eq!(asked.s.service.get("/inbox").await["items"], json!([]));
    let path = format!("/requests/{}/answer", asked.request);
    let by = asked.s.service.get(&path).await;
    assert_eq!(by["device"]["name"], "Pixel", "{by}");
    assert_eq!(by["execution"], json!(asked.s.run), "{by}");

    // Too late to say something else in the conversation, or in the document.
    let (status, error) = asked.in_conversation("Yes, remove it").await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(code(&error), "already_answered");
    let (_, error) = asked.in_document(json!({ "option": "yes" })).await;
    assert_eq!(code(&error), "answer_delivered");
    asked.hears_it_once("No, keep it").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_answer_of_the_conversation_settles_the_document() {
    let env = Env::no_repo();
    for (words, option, text) in [
        ("No, keep it", json!("no"), Value::Null),
        ("Keep half of it", Value::Null, json!("Keep half of it")),
    ] {
        let asked = asked(&env).await;
        let (status, error) = asked.in_conversation(words).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{error}");
        let answer = asked.question().await["answer"].clone();
        assert_eq!(answer["state"], "delivered", "{answer}");
        assert_eq!(answer["option"], option, "{answer}");
        assert_eq!(answer["text"], text, "{answer}");
        let (_, error) = asked.in_document(json!({ "option": "yes" })).await;
        assert_eq!(code(&error), "answer_delivered");
        asked.hears_it_once(words).await;
    }
}

/// A message to an agent that waits on its question answers it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_that_answers_settles_the_document_too() {
    let env = Env::no_repo();
    let asked = asked(&env).await;
    let path = format!("/tasks/{}/messages", asked.s.task);
    let body = json!({
        "text": "Keep half of it",
        "to": { "execution": asked.s.run, "agent": "lead-1" },
    });
    let sent = asked.s.service.post(&path, body).await;
    assert_eq!(sent["answered"], asked.request.as_str(), "{sent}");
    let question = asked.delivered().await;
    assert_eq!(question["answer"]["text"], "Keep half of it");
    asked.hears_it_once("Keep half of it").await;
}

/// The agent asks in the conversation what the human already answered in its document.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_that_waits_is_given_to_the_agent_that_asks_again() {
    let env = Env::no_repo();
    for from_document in [true, false] {
        let s = start(&env).await;
        let lead = s.puppets.wait("lead", 0).await;
        lead.ok("publish_document", document()).await;
        let path = format!("{}/audit/questions/q1/answer", s.documents);
        let first = s.service.post(&path, json!({ "option": "no" })).await;
        assert_eq!(first["questions"][0]["answer"]["state"], "waiting");
        let told = ask(&lead);
        let item = s.service.wait_for_inbox().await;
        let request = item["request"].as_str().unwrap().to_owned();
        let asked = Asked {
            s,
            lead,
            request,
            told,
        };
        let (status, error) = match from_document {
            true => asked.in_document(json!({ "option": "no" })).await,
            false => asked.in_conversation("No, keep it").await,
        };
        assert!(status.is_success(), "{error}");
        let question = asked.question().await;
        assert_eq!(question["answer"]["state"], "delivered", "{question}");
        assert_eq!(question["answer"]["option"], "no", "{question}");
        asked.hears_it_once("No, keep it").await;
    }
}

/// Two screens answer at the same time: one of them wins, for both records.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_answers_at_once_leave_one() {
    let env = Env::no_repo();
    for _ in 0..8 {
        let asked = asked(&env).await;
        let ((document, _), (conversation, _)) = tokio::join!(
            asked.in_document(json!({ "option": "yes" })),
            asked.in_conversation("No, keep it"),
        );
        assert_ne!(
            document.is_success(),
            conversation.is_success(),
            "{document} {conversation}"
        );
        let (won, words) = match document.is_success() {
            true => ("yes", "Yes, remove it"),
            false => ("no", "No, keep it"),
        };
        let question = asked.question().await;
        assert_eq!(question["answer"]["option"], won, "{question}");
        asked.hears_it_once(words).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_the_document_refuses_is_given_to_nobody() {
    let env = Env::no_repo();
    let asked = asked(&env).await;
    let long = "x".repeat(4001);
    let (status, error) = asked.in_conversation(&long).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{error}");
    assert_eq!(code(&error), "invalid_answer");
    let (_, error) = asked.in_document(json!({ "text": long })).await;
    assert_eq!(code(&error), "invalid_answer");
    let (_, error) = asked
        .in_document(json!({ "option": "no", "mark": "another" }))
        .await;
    assert_eq!(code(&error), "question_changed");
    assert_eq!(asked.question().await["answer"], Value::Null);
    let item = asked.s.service.wait_for_inbox().await;
    assert_eq!(item["request"], asked.request.as_str());

    let (status, _) = asked.in_conversation(&"x".repeat(4000)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(asked.question().await["answer"]["state"], "delivered");
    asked.told.await.unwrap();
    asked.s.service.shutdown();
}

/// The service dies after the agent got the answer and before the task knows it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_between_the_two_loses_nothing() {
    let env = Env::no_repo();
    let mut asked = asked(&env).await;
    let (status, _) = asked.in_conversation("No, keep it").await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    asked.s.service.crash();
    cut(&env.task_folder(&asked.s.task).events(), |event| {
        let kind = event["type"].as_str().unwrap_or_default();
        kind.starts_with("document_question_answered")
            || kind.starts_with("document_answer_delivery")
    });
    asked.s.service = again(&env, &asked.s.puppets);
    let question = asked.question().await;
    assert_eq!(question["answer"]["state"], "delivered", "{question}");
    assert_eq!(question["answer"]["option"], "no");
    asked.s.service.shutdown();
}
