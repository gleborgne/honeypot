use std::sync::Arc;
use std::time::{Duration, Instant};

use honeypot_core::answered::DeviceRef;
use serde_json::json;

use super::*;
use crate::cache::CachedClient;
use crate::mock::MockClient;
use crate::mock::board::BIG_TASK;
use crate::remote::RemoteClient;
use crate::visit::tests::serve;

fn target(task: &str, execution: Option<&str>, version: Option<u32>) -> ResultTarget {
    ResultTarget {
        task: task.into(),
        execution: execution.map(ExecutionId::from),
        version,
    }
}

#[test]
fn a_result_is_asked_for_a_run_and_a_version() {
    let body = json!({
        "target": { "task": "t 1", "execution": "e1", "version": 2 },
        "work": "audit", "status": "succeeded",
        "document": { "name": "audit", "version": 2, "last_version": 3, "kind": "audit",
            "title": "Audit", "summary": "", "at": "2026-12-24T10:00:00Z",
            "by": { "by": "agent", "execution": "e1", "agent": "dev-1" },
            "execution": "e1", "code": "abc" },
        "said": null, "files": null, "tests": null, "points": {},
        "questions": { "open": 1, "answered": 1 }, "stale": 3, "failure": null,
        "author": { "by": "agent", "execution": "e1", "agent": "dev-1", "name": "dev" },
        "read_version": 1,
    });
    let (client, server) = serve("200 OK", &body.to_string());
    let result = client.result(&target("t 1", Some("e1"), Some(2))).unwrap();
    assert_eq!(result.facts.stale, Some(3));
    assert_eq!(result.author.unwrap().name.as_deref(), Some("dev"));
    assert_eq!(result.read_version, Some(1));
    let asked = server.join().unwrap();
    assert!(
        asked.starts_with("GET /api/v1/tasks/t%201/result?execution=e1&version=2 "),
        "{asked}"
    );
}

#[test]
fn a_reaction_is_taken_back_with_what_it_made() {
    let body = json!({
        "made": { "kind": "message", "execution": "e1", "agent": "dev-1", "id": "m1" },
        "can_undo": true, "to": { "by": "agent", "execution": "e1", "agent": "dev-1" },
    });
    let (client, server) = serve("201 Created", &body.to_string());
    let reaction = Reaction {
        kind: ReactionKind::Ask,
        version: 2,
        quote: "The cache".into(),
        text: Some("Why?".into()),
    };
    let task = TaskId::from("t1");
    let reacted = client.react(&task, "audit", &reaction).unwrap();
    assert!(reacted.can_undo);
    let asked = server.join().unwrap();
    let (line, sent) = asked.split_once('\n').unwrap();
    assert!(line.contains("/tasks/t1/documents/audit/reactions "));
    let sent: serde_json::Value = serde_json::from_str(sent).unwrap();
    assert_eq!(
        sent,
        json!({ "kind": "ask", "version": 2, "quote": "The cache", "text": "Why?" })
    );

    let (client, server) = serve("204 No Content", "");
    client.undo_reaction(&task, &reacted.made).unwrap();
    let asked = server.join().unwrap();
    let (line, sent) = asked.split_once('\n').unwrap();
    assert!(line.contains("/tasks/t1/reactions/undo "));
    let sent: serde_json::Value = serde_json::from_str(sent).unwrap();
    assert_eq!(sent, body["made"]);
}

#[test]
fn an_answer_is_an_option_or_words() {
    let sent = |reply: QuestionReply| serde_json::to_value(reply).unwrap();
    assert_eq!(
        sent(QuestionReply::Option("no".into())),
        json!({ "option": "no" })
    );
    assert_eq!(
        sent(QuestionReply::Text("Later".into())),
        json!({ "text": "Later" })
    );
}

#[test]
fn an_answer_names_the_question_the_human_saw() {
    let reply = QuestionReply::Option("no".into());
    for (mark, expected) in [
        (Some("a1b2"), json!({ "option": "no", "mark": "a1b2" })),
        (None, json!({ "option": "no" })),
    ] {
        let refused = r#"{"error":{"code":"question_changed","message":"changed"}}"#;
        let (client, server) = serve("409 Conflict", refused);
        let answer = client.answer_question_seen(&"t1".into(), "plan", ("q1", mark), &reply);
        let Err(ClientError::Api { code, .. }) = answer else {
            panic!("{answer:?}");
        };
        assert_eq!(code, "question_changed");
        let asked = server.join().unwrap();
        let (line, sent) = asked.split_once('\n').unwrap();
        assert!(line.contains("/tasks/t1/documents/plan/questions/q1/answer "));
        let sent: serde_json::Value = serde_json::from_str(sent).unwrap();
        assert_eq!(sent, expected);
    }
}

#[test]
fn the_answer_of_a_phone_names_it() {
    let (client, server) = serve("404 Not Found", "");
    let device = DeviceRef {
        id: "d1".into(),
        name: "Pixel".into(),
    };
    let reply = QuestionReply::Option("no".into());
    let asked = ("q1", Some("a1b2"));
    let _ = client.answer_question_from(&device, &"t1".into(), "plan", asked, &reply);
    let asked = server.join().unwrap();
    let (line, sent) = asked.split_once('\n').unwrap();
    assert!(line.contains("/tasks/t1/documents/plan/questions/q1/answer "));
    let sent: serde_json::Value = serde_json::from_str(sent).unwrap();
    let expected = json!({ "option": "no", "mark": "a1b2", "device": device });
    assert_eq!(sent, expected);
}

#[test]
fn the_answers_of_a_phone_leave_together() {
    let (client, server) = serve("404 Not Found", "");
    let device = DeviceRef {
        id: "d1".into(),
        name: "Pixel".into(),
    };
    let answers = vec![QuestionAnswer {
        document: "plan".into(),
        question: "q1".into(),
        option: Some("no".into()),
        text: None,
        mark: Some("a1b2".into()),
    }];
    let _ = client.send_answers_from(&device, &"t1".into(), &SendAnswers { answers });
    let asked = server.join().unwrap();
    let (line, sent) = asked.split_once('\n').unwrap();
    assert!(line.contains("/tasks/t1/answers "));
    let sent: serde_json::Value = serde_json::from_str(sent).unwrap();
    let answer = json!({ "document": "plan", "question": "q1", "option": "no", "mark": "a1b2" });
    assert_eq!(sent, json!({ "answers": [answer], "device": device }));
}

/// Asks again until the cache has it.
fn read<T>(ask: impl Fn() -> ClientResult<T>) -> T {
    let start = Instant::now();
    loop {
        match ask() {
            Err(ClientError::Loading) if start.elapsed() < Duration::from_secs(20) => {
                std::thread::sleep(Duration::from_millis(5));
            }
            answer => return answer.unwrap(),
        }
    }
}

#[test]
fn the_cache_reads_a_document_again_after_an_answer() {
    let client = CachedClient::new(Arc::new(MockClient::new()));
    let task = TaskId::from(BIG_TASK);
    let open = |client: &CachedClient| {
        let questions = read(|| client.task_questions(&task));
        questions
            .iter()
            .filter(|q| q.asked.answer.is_none())
            .count()
    };
    let before = open(&client);
    let first = read(|| client.task_questions(&task)).remove(0);
    let reply = QuestionReply::Text("Oui".into());
    client
        .answer_question(&task, &first.document, &first.asked.question.id, &reply)
        .unwrap();
    let start = Instant::now();
    while open(&client) == before {
        assert!(start.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(open(&client), before - 1);
}
