//! What a task did, what its documents ask, and what the human does with a passage.

use honeypot_client::results::ResultsClient;

use super::*;

const VAGUE: &str = "/api/tasks/t-vague";
const AUDIT: &str = "/api/tasks/t-vague/documents/audit-performance";
const SECOND: &str = "/api/tasks/t-vague/documents/audit-performance/questions/q2/answer";

fn reaction(kind: &str, quote: &str, text: &str) -> Value {
    json!({ "key": format!("{kind} {text}"), "kind": kind, "version": 2, "quote": quote, "text": text })
}

fn texts<'a>(list: &'a Value, field: &str) -> Vec<&'a str> {
    let list = list.as_array().expect("a list").iter();
    list.map(|one| one[field].as_str().unwrap_or_default())
        .collect()
}

#[tokio::test]
async fn a_task_tells_what_it_did_batch_after_batch() {
    let phone = Phone::on(MockClient::new()).await;
    let task = phone.read(VAGUE).await;
    let standing = &task["standing"];
    assert_eq!(standing["title"], "Where it stands");
    // The note of the concierge is older than what the agents do now.
    assert_eq!(standing["author"], "Observed by HoneyPot");
    let before = standing["before"].as_str().expect("the note");
    assert!(before.starts_with("Before, "), "{before}");
    // The tests are the text itself: they are not said again under it.
    assert_eq!(standing["facts"][0]["kind"], "files");
    assert_eq!(standing["facts"][0]["changes"], true);
    let batches = task["logbook"]["batches"].as_array().expect("batches");
    let numbers: Vec<_> = batches.iter().map(|b| b["number"].as_u64()).collect();
    assert_eq!(numbers, [Some(3), Some(2), Some(1)], "the newest first");
    assert_eq!(batches[0]["open"], true);
    assert!(batches[1]["open"] == false && batches[1]["folded"].is_string());
    // The phone only has the changes of a run: those of a batch are words.
    assert_eq!(batches[0]["facts"][0]["kind"], "files");
    assert_eq!(batches[0]["facts"][0]["changes"], false);
    let place = &batches[0]["facts"][2]["document"];
    assert_eq!(
        place,
        &json!({ "name": "compte-rendu-lot-4", "version": 1 })
    );
    // The question that waits, then the answered one that can still change.
    assert_eq!(texts(&task["questions"], "id"), ["q2", "q1"]);
    assert!(task["questions"][1]["answered"]["change"].is_string());
}

#[tokio::test]
async fn a_task_that_is_over_says_what_was_done_and_a_failed_one_why() {
    let phone = Phone::on(MockClient::new()).await;
    let done = phone.read("/api/tasks/t-webhook").await;
    assert_eq!(done["standing"]["title"], "What was done");
    assert_eq!(done["standing"]["document"]["name"], "summary");
    assert_eq!(done["result"], Value::Null, "said once");
    let failed = phone.read("/api/tasks/t-perf").await;
    assert_eq!(failed["result"]["failed"], true, "{}", failed["result"]);
    let review = phone.read(REVIEW).await;
    // The files are counted once, from git: another count beside it would contradict it.
    assert_eq!(
        texts(&review["result"]["facts"], "kind"),
        ["tests_passed", "points"]
    );
    assert!(review["review"]["files"].is_number());
    // Nothing was asked of an agent: no box.
    let empty = phone.read("/api/tasks/t-docs").await;
    assert_eq!(empty["logbook"], Value::Null);
}

#[tokio::test]
async fn a_document_is_read_version_after_version() {
    let phone = Phone::on(MockClient::new()).await;
    let newest = phone.read(AUDIT).await;
    assert_eq!(newest["version_label"], "Version 2");
    assert_eq!(newest["stale"], "The code changed 3 times since");
    assert_eq!(newest["essential"]["title"], "In short");
    assert_eq!(texts(&newest["decide"]["cards"], "id"), ["q2", "q1"]);
    let kinds = texts(&newest["gestures"], "kind");
    assert_eq!(kinds, ["note", "ask", "review", "point"]);

    let old = phone.read(&format!("{AUDIT}/versions/1")).await;
    assert_eq!(old["old"]["go"], "Go to version 2");
    assert_eq!(old["gestures"], json!([]), "an old version is only read");
    assert_eq!(old["decide"], Value::Null);

    // Read, then compared with that reading.
    phone.write(&format!("{AUDIT}/read/1"), json!({})).await;
    let since = &phone.read(AUDIT).await["since"];
    assert_eq!(since["version"], 1);
    let compared = phone.read(&format!("{AUDIT}/compare/1")).await;
    let against = "Version 2, compared with version 1";
    assert!((compared["text"].as_str().expect("text")).starts_with(against));
    let parts = texts(&compared["parts"], "kind");
    assert!(parts.contains(&"changed") && parts.contains(&"removed"));
    let explain = format!("{AUDIT}/explain/1");
    let (status, explained) = phone.send("POST", &explain, Some(json!({}))).await;
    assert!(
        status == 200 && explained["text"].is_string(),
        "{explained}"
    );
    phone.write(&format!("{AUDIT}/read/2"), json!({})).await;
    assert_eq!(phone.read(AUDIT).await["since"], Value::Null);
}

#[tokio::test]
async fn a_question_of_a_document_is_answered_and_changed() {
    let phone = Phone::on(MockClient::new()).await;
    let cards = phone.read(AUDIT).await["decide"]["cards"].take();
    let mut cards = cards.as_array().expect("cards").iter();
    let mark = &cards.find(|card| card["id"] == "q2").expect("q2")["mark"];
    let shown = |mut body: Value| {
        body["mark"] = mark.clone();
        body
    };
    phone.write(SECOND, shown(json!({ "option": "2-5" }))).await;
    let cards = phone.read(AUDIT).await["decide"]["cards"].take();
    assert!(texts(&cards, "id").contains(&"q2"));
    assert!((cards.as_array().expect("cards").iter()).all(|card| card["answered"].is_object()));
    phone
        .write(SECOND, shown(json!({ "text": " 3 secondes " })))
        .await;
    let asked = phone.pc.task_questions(&"t-vague".into()).expect("asked");
    let second = asked.iter().find(|q| q.asked.question.id == "q2");
    let answer = second.expect("q2").asked.answer.clone().expect("answered");
    assert_eq!(answer.text.as_deref(), Some("3 secondes"));

    for (body, why) in [
        (json!({}), (400, "words_needed")),
        (json!({ "text": "  " }), (400, "words_needed")),
        (json!({ "option": "7" }), (400, "not_a_choice")),
        (json!({ "option": "2", "text": "x" }), (400, "bad_request")),
        (
            json!({ "option": "2", "request": "r" }),
            (400, "bad_request"),
        ),
        (json!({ "text": "x".repeat(70_000) }), (413, "too_large")),
    ] {
        assert_eq!(
            phone.refused(SECOND, shown(body)).await,
            (why.0, why.1.into())
        );
    }
}

#[tokio::test]
async fn a_gesture_on_a_passage_is_done_once_and_taken_back() {
    let phone = Phone::on(MockClient::new()).await;
    let react = format!("{AUDIT}/react");
    let notes = || {
        let notes = phone.pc.private_notes(&"t-vague".into());
        notes.expect("notes").len()
    };
    let before = notes();
    let note = reaction("note", "Les images : 4,2 Mo", "à revoir");
    let (status, done) = phone.send("POST", &react, Some(note.clone())).await;
    assert_eq!(status, 200, "{done}");
    assert_eq!(notes(), before + 1);
    // Sent again after a cut: the same note.
    let (_, again) = phone.send("POST", &react, Some(note)).await;
    assert_eq!((&again, notes()), (&done, before + 1));
    let undo = format!("{VAGUE}/reactions/undo");
    phone.write(&undo, done["made"].clone()).await;
    assert_eq!(notes(), before);

    let asked = reaction("ask", "Les images : 4,2 Mo", "Avec le cache ?");
    let (status, asked) = phone.send("POST", &react, Some(asked)).await;
    assert_eq!((status, &asked["made"]["kind"]), (200, &json!("message")));
    phone.write(&undo, asked["made"].clone()).await;

    for (body, status) in [
        (reaction("note", " ", "nothing selected"), 400),
        (reaction("ask", "Les images", " "), 400),
        (reaction("erase", "Les images", "x"), 400),
        (reaction("note", "Les images", &"x".repeat(5_000)), 400),
        (reaction("note", "Les images", &"x".repeat(70_000)), 413),
    ] {
        assert_eq!(phone.refused(&react, body).await.0, status);
    }
    let point = json!({ "kind": "point", "id": 1, "task": "t-docs" });
    assert_eq!(phone.refused(&undo, point).await.0, 400);
    assert_eq!(notes(), before);
}

#[tokio::test]
async fn a_document_of_another_task_does_not_exist() {
    let phone = Phone::on(MockClient::new()).await;
    for of in [
        "t-docs/documents/audit-performance",
        "nobody/documents/audit-performance",
        "t-vague/documents/nothing",
    ] {
        let of = format!("/api/tasks/{of}");
        for read in ["", "/versions/1", "/compare/1"] {
            let (status, _) = phone.send("GET", &format!("{of}{read}"), None).await;
            assert_eq!(status, 404, "{of}{read}");
        }
        for (write, body) in [
            ("/read/1", json!({})),
            ("/explain/1", json!({})),
            ("/questions/q2/answer", json!({ "option": "2" })),
            ("/react", reaction("note", "Les images", of.as_str())),
        ] {
            let refused = phone.refused(&format!("{of}{write}"), body).await;
            assert_eq!(refused.0, 404, "{of}{write} {}", refused.1);
        }
    }
    for path in [
        "/versions/99",
        "/versions/x",
        "/compare/2",
        "/compare/0",
        "/compare/-1",
    ] {
        let (status, _) = phone.send("GET", &format!("{AUDIT}{path}"), None).await;
        assert_eq!(status, 404, "{path}");
    }
    let unknown = AUDIT.to_owned() + "/questions/q9/answer";
    let refused = phone.refused(&unknown, json!({ "text": "x" })).await;
    assert_eq!(refused, (404, "not_found".into()));
}

#[tokio::test]
async fn the_concierge_tells_what_happened_with_links_of_the_phone() {
    let phone = Phone::on(MockClient::new()).await;
    let (status, story) = phone.send("POST", "/api/story", Some(json!({}))).await;
    assert_eq!(status, 200);
    let text = story["text"].as_str().expect("text");
    assert!(text.contains("](#/tasks/t-vague)") && !text.contains("](task:"));
    assert!(story["author"].is_string() && story["again"].is_string());
}

#[tokio::test]
async fn the_last_report_says_what_changed_since_and_whether_it_was_read() {
    let phone = Phone::on(MockClient::new()).await;
    let report = phone.read("/api/tasks/t-theme").await["latest_report"].clone();
    assert_eq!(report["document"], "summary");
    assert_eq!(report["unread"], true);
    // Its reviewer asks for corrections: they come first.
    assert_eq!(report["first"], false);
    assert_eq!(report["changed"], "2 files changed since");
    phone
        .write("/api/tasks/t-theme/documents/summary/read/1", json!({}))
        .await;
    let report = phone.read("/api/tasks/t-theme").await["latest_report"].clone();
    assert_eq!(report["unread"], false);
    // Its audit, without a report; nothing without either.
    let audit = phone.read(VAGUE).await["latest_report"].clone();
    assert!(audit["document"].is_string(), "{audit}");
    let empty = phone.read("/api/tasks/t-azure").await;
    assert_eq!(empty["latest_report"], Value::Null);
}
