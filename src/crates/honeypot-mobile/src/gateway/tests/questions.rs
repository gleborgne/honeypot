//! The questions of the documents: an answer is for the text the phone showed, and one answer is
//! enough when the agent asks the same in the conversation.

use honeypot_client::ServiceClient;
use honeypot_client::results::ResultsClient;

use super::*;

const ASKED: &str = "/api/tasks/t-schema/documents/plan/questions/q1/answer";

/// The only answer to the only question of the documents of the task, if it has one.
fn given(site: &Site, task: &str) -> Option<String> {
    let questions = site.client.task_questions(&task.into()).expect("questions");
    let answer = questions[0].asked.answer.clone()?;
    answer.option.or(answer.text)
}

fn waits(site: &Site, id: &str) -> bool {
    let inbox = site.client.inbox().expect("inbox");
    inbox.iter().any(|decision| decision.id.as_str() == id)
}

#[tokio::test]
async fn an_answer_never_goes_to_another_question() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let task = site.read("/api/tasks/t-schema", &pass).await.json();
    let mark = task["questions"][0]["mark"].clone();
    assert!(mark.is_string(), "{task}");
    for old in [json!("of another text"), Value::Null] {
        let body = json!({ "option": "oui", "mark": old });
        let reply = site.write(ASKED, &pass, body).await;
        assert_eq!(reply.refusal(), refused(409, "question_changed"), "{old}");
        let said = reply.json()["error"]["message"].clone();
        assert_eq!(
            said,
            "The question changed since you read it. Read it again, then answer."
        );
    }
    assert_eq!(given(&site, "t-schema"), None);
    let body = json!({ "option": "oui", "mark": mark });
    let reply = site.write(ASKED, &pass, body).await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.json());
    assert_eq!(given(&site, "t-schema").as_deref(), Some("oui"));
}

#[tokio::test]
async fn answers_leave_together_or_not_at_all() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let task = site.read("/api/tasks/t-schema", &pass).await.json();
    let mark = task["questions"][0]["mark"].clone();
    let path = "/api/tasks/t-schema/answers";
    let answer = |mark: Value| json!({ "document": "plan", "question": "q1", "option": "oui", "mark": mark });
    let body = json!({ "answers": [answer(mark.clone()), answer(json!("of another text"))] });
    let reply = site.write(path, &pass, body).await;
    assert_eq!(reply.refusal(), refused(409, "question_changed"));
    assert_eq!(given(&site, "t-schema"), None);

    let reply = site
        .write(path, &pass, json!({ "answers": [answer(mark)] }))
        .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.json());
    assert_eq!(given(&site, "t-schema").as_deref(), Some("oui"));
    let task = site.read("/api/tasks/t-schema", &pass).await.json();
    let answered = task["questions"][0]["answered"].clone();
    assert_eq!(answered["kept"], false, "an agent has it: {answered}");
}

#[tokio::test]
async fn a_question_asked_twice_is_answered_once_from_either_side() {
    let twice = || MockClient::new().with_a_question_asked_twice();
    // From the card of the document.
    let site = Site::on(Devices::in_memory(), twice());
    let pass = site.phone("Phone").await;
    let task = site.read("/api/tasks/t-csv", &pass).await.json();
    assert_eq!(task["questions"].as_array().map(Vec::len), Some(1));
    assert!(task["ask"].is_null(), "one card is enough: {task}");
    let body = json!({ "option": "o1", "mark": task["questions"][0]["mark"] });
    let path = "/api/tasks/t-csv/documents/plan/questions/q1/answer";
    let reply = site.write(path, &pass, body).await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.json());
    assert_eq!(given(&site, "t-csv").as_deref(), Some("o1"));
    assert!(!waits(&site, "req-question"));
    let answered = site
        .client
        .answered(&"req-question".into())
        .expect("by whom");
    assert_eq!(answered.device.map(|d| d.name).as_deref(), Some("Phone"));

    // From the conversation, as the Board and the page of a request do.
    for (text, kept) in [("UTC", "o1"), ("Both", "Both")] {
        let site = Site::on(Devices::in_memory(), twice());
        let pass = site.phone("Phone").await;
        let body = json!({ "kind": "reply", "text": text, "confirmed": true });
        let path = "/api/requests/req-question/answer";
        let reply = site.write(path, &pass, body).await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.json());
        assert!(!waits(&site, "req-question"));
        assert_eq!(given(&site, "t-csv").as_deref(), Some(kept));
    }
}

/// Whichever card it comes from: an answer one of the two refuses is given to nobody.
#[tokio::test]
async fn an_answer_the_document_refuses_reaches_nobody() {
    let site = Site::on(
        Devices::in_memory(),
        MockClient::new().with_a_question_asked_twice(),
    );
    let pass = site.phone("Phone").await;
    let task = site.read("/api/tasks/t-csv", &pass).await.json();
    let long = "x".repeat(4_001);
    let of_document = json!({ "text": long, "mark": task["questions"][0]["mark"] });
    let of_request = json!({ "kind": "reply", "text": long, "confirmed": true });
    for (path, body) in [
        (
            "/api/tasks/t-csv/documents/plan/questions/q1/answer",
            of_document,
        ),
        ("/api/requests/req-question/answer", of_request),
    ] {
        let reply = site.write(path, &pass, body).await;
        assert_eq!(reply.refusal(), refused(409, "invalid_answer"), "{path}");
        let said = reply.json()["error"]["message"].to_string();
        assert!(said.contains("4,000 characters"), "{said}");
        assert!(waits(&site, "req-question"), "{path}");
        assert_eq!(given(&site, "t-csv"), None, "{path}");
    }
}
