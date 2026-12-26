use super::*;
use crate::visit::tests::serve;

const ENTRY: &str = r#"{"batch":"r1-4","number":1,"asked":["Fix the menu"],
    "started_at":"2026-12-24T17:00:00Z","ended_at":"2026-12-24T17:40:00Z","outcome":"interrupted",
    "facts":{"files":{"count":3,"exact":true,"at":"2026-12-24T17:40:00Z"}},
    "note":{"done":["The menu closes."],"left":[],"decide":[],"now":"It is done.",
            "by":{"by":"concierge"},"at":"2026-12-24T17:41:00Z"}}"#;

fn task() -> TaskId {
    "t 1".into()
}

#[test]
fn the_logbook_is_read_with_its_notes() {
    let body = format!(
        r#"{{"entries":[{ENTRY}],"more":2,"standing":null,"writing":["r1-4"],
            "note_unavailable":"budget"}}"#
    );
    let (client, server) = serve("200 OK", &body);
    let logbook = client.logbook(&task()).unwrap();
    assert_eq!((logbook.entries.len(), logbook.more), (1, 2));
    assert_eq!(logbook.writing, [BatchId::from("r1-4")]);
    let note = logbook.entries[0].note.as_ref().unwrap();
    assert_eq!(note.note.done, ["The menu closes."]);
    let asked = server.join().unwrap();
    assert!(
        asked.starts_with("GET /api/v1/tasks/t%201/logbook "),
        "{asked}"
    );
}

#[test]
fn an_older_service_has_an_empty_logbook() {
    let (client, _server) = serve("404 Not Found", "");
    assert_eq!(client.logbook(&task()).unwrap(), Logbook::default());
    let unknown = r#"{"error":{"code":"unknown_task","message":"no"}}"#;
    let (client, _server) = serve("404 Not Found", unknown);
    assert!(client.logbook(&task()).is_err());
}

#[test]
fn the_reason_of_the_concierge_is_said() {
    let refused = |more: &str| {
        let body =
            format!(r#"{{"error":{{"code":"concierge_unavailable","message":"no"{more}}}}}"#);
        let (client, server) = serve("409 Conflict", &body);
        let error = client.split_into_points(&task(), "a\nb").unwrap_err();
        let asked = server.join().unwrap();
        assert!(asked.starts_with("POST /api/v1/tasks/t%201/points/split "));
        assert!(asked.ends_with(r#"{"text":"a\nb"}"#), "{asked}");
        error
    };
    let budget = refused(r#","reason":"budget""#);
    assert_eq!(budget, ClientError::ConciergeUnavailable("budget".into()));
    let other = ClientError::ConciergeUnavailable("other".into());
    assert_eq!(refused(""), other);
    // A reason of a newer service has a sentence too.
    let newer = ClientError::ConciergeUnavailable("asleep".into());
    assert_eq!(newer.to_string(), other.to_string());
    assert_ne!(budget.to_string(), other.to_string());
}

#[test]
fn each_text_is_asked_with_its_words() {
    let (client, server) = serve("200 OK", ENTRY);
    let note = BatchNote {
        done: vec!["Done.".into()],
        ..BatchNote::default()
    };
    client.write_note(&task(), &"r1-4".into(), &note).unwrap();
    let asked = server.join().unwrap();
    assert!(asked.starts_with("PUT /api/v1/tasks/t%201/logbook/r1-4 "));
    assert!(asked.contains(r#""done":["Done."]"#), "{asked}");

    let (client, server) = serve("200 OK", ENTRY);
    client.redo_note(&task(), &"r1-4".into(), true).unwrap();
    let asked = server.join().unwrap();
    assert!(asked.starts_with("POST /api/v1/tasks/t%201/logbook/r1-4/redo "));
    assert!(asked.ends_with(r#"{"force":true}"#), "{asked}");

    let (client, server) = serve("200 OK", r#"{"text":null}"#);
    let same = client.explain_versions(&task(), "the plan", 1, 2);
    assert_eq!(same.unwrap(), None);
    let asked = server.join().unwrap();
    assert!(asked.starts_with("POST /api/v1/tasks/t%201/documents/the%20plan/explain "));
    assert!(asked.ends_with(r#"{"from":1,"to":2}"#), "{asked}");

    let body = r#"{"since":"2026-12-24T17:00:00Z","lines":["One."],"tasks":["t1"],"left_out":1}"#;
    let (client, server) = serve("200 OK", body);
    let happened = client.what_happened(None).unwrap();
    assert_eq!((happened.lines.len(), happened.left_out), (1, 1));
    assert!(server.join().unwrap().ends_with(r#"{"since":null}"#));

    let (client, server) = serve("200 OK", r#"{"title":"T","body":"- b\n"}"#);
    let text = client.pull_request_text(&task(), "fr", true).unwrap();
    assert_eq!(text.title, "T");
    let asked = server.join().unwrap();
    assert!(asked.starts_with("POST /api/v1/tasks/t%201/pull-request-text "));
    let body: Json = serde_json::from_str(asked.lines().last().unwrap()).unwrap();
    assert_eq!(body, json!({ "language": "fr", "again": true }));
}
