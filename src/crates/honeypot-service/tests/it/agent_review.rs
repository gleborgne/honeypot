//! The review of a work by another agent (spec §8): what the reviewer is told, how a review ends,
//! what becomes of each remark, and the one the human asks for at the launch.

use crate::code::git_out;
use crate::common::puppet::Puppet;
use crate::common::*;
use crate::document_answers::again;
use crate::points::{add, cut, id, points};
use crate::points_sending::{point, wait_state};
use crate::review_guide::{Reviewed, reviewed};
use honeypot_harness::TokenUsage;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

impl Reviewed {
    async fn review(&self, method: Method, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let path = format!("/tasks/{}/agent-review{path}", self.s.task);
        self.s.service.call(method, &path, body).await
    }

    async fn task(&self) -> Value {
        let path = format!("/tasks/{}", self.s.task);
        self.s.service.get(&path).await
    }

    async fn asks(&self, body: Value) -> (Value, Puppet) {
        let before = self.s.puppets.count("reviewer");
        let (status, review) = self.review(Method::POST, "", Some(body)).await;
        assert_eq!(status, StatusCode::CREATED, "{review}");
        assert_eq!(review["state"]["kind"], "running");
        (review, self.s.puppets.wait("reviewer", before).await)
    }

    async fn ends(&self, state: &str) -> Value {
        wait_for(&format!("a review {state}"), || async {
            let task = self.task().await;
            let review = task["agent_review"].clone();
            (review["state"]["kind"] == state).then_some(review)
        })
        .await
    }

    async fn decides(&self, body: Value) -> (StatusCode, Value) {
        self.review(Method::POST, "/remarks", Some(body)).await
    }

    async fn approves(&self) {
        let request = self.guide().await["request"].clone();
        let request = request.as_str().unwrap();
        let path = format!("/executions/{}/requests/{request}/answer", self.s.run);
        self.s
            .service
            .post(&path, json!({ "kind": "approve" }))
            .await;
        self.s
            .service
            .wait_for_status(&self.s.run, "succeeded")
            .await;
    }

    /// The work is ready, with one file.
    async fn is_ready(&self) {
        self.write("src/search.ts", "find\n");
        self.completes().await;
    }
}

fn verdict() -> Value {
    json!({
        "verdict": "request_changes",
        "comments": "Three remarks.",
        "criteria": [{ "id": 1, "passed": false, "note": "Nothing prints." }],
        "remarks": [
            { "severity": "light", "title": "A name", "text": "Unclear." },
            { "severity": "grave", "title": "Accents", "text": "Not found.",
              "place": { "path": "src/search.ts", "lines": "1" } },
            { "severity": "medium", "title": "No greeting", "criterion": 1 },
        ],
    })
}

async fn answers(reviewer: &Puppet, tokens: u64) {
    reviewer.ok("submit_verdict", verdict()).await;
    let usage = TokenUsage {
        input_tokens: tokens,
        output_tokens: 1_000,
        ..TokenUsage::default()
    };
    reviewer.end_turn_with(Some(usage));
}

/// The number of the remark `title`.
fn remark(review: &Value, title: &str) -> u64 {
    let mut remarks = review["remarks"].as_array().unwrap().iter();
    let found = remarks.find(|r| r["title"] == title);
    found.unwrap()["id"].as_u64().unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_reviewer_gets_the_request_and_the_code_and_nothing_private() {
    let r = reviewed(&["Find with accents"]).await;
    let service = &r.s.service;
    // Of the human alone: a private point, a point not sent yet, the review they write.
    let private = format!("/tasks/{}/private-points", r.s.task);
    let body = json!({ "text": "SECRET-PRIVATE" });
    service.post(&private, body).await;
    add(service, &r.s.task, "SECRET-UNSENT", None).await;
    let draft = json!({
        "revision": 0,
        "message": "SECRET-DRAFT",
        "comments": [{ "path": "src/search.ts", "text": "SECRET-COMMENT" }],
    });
    let path = format!("/tasks/{}/review-draft", r.s.task);
    let (status, error) = service.call(Method::PUT, &path, Some(draft)).await;
    assert!(status.is_success(), "{error}");
    // Of the first agent: what it says of its work.
    let note = json!({ "topic": "search", "text": "REASONING-NOTE" });
    r.lead.ok("write_note", note).await;
    r.does(r.ids[0], "src/search.ts", "find accents\n").await;
    let done = json!({ "summary": "REASONING-SUMMARY" });
    r.lead.ok("complete_step", done).await;
    r.lead.answers("REASONING-MESSAGE");
    r.waits().await;

    let (review, reviewer) = r.asks(json!({})).await;
    let told = reviewer.prompts().join("\n");
    for known in [
        "Speed up the site",
        "Print hello on start.",
        "the greeting is printed",
        "Find with accents",
        "`src/search.ts`: +1",
        "+find accents",
    ] {
        assert!(told.contains(known), "no {known:?} in {told}");
    }
    for hidden in ["SECRET", "REASONING", "npm test: 48 pass"] {
        assert!(!told.contains(hidden), "{hidden:?} in {told}");
    }
    // Nor can it read them with its tools.
    let list = json!({ "name": "task-points" });
    let (_, read) = reviewer.tool("read_document", list).await;
    let (_, notes) = reviewer.tool("read_notes", json!({})).await;
    for text in [&read, &notes] {
        assert!(!text.contains("SECRET"), "{text}");
        assert!(!text.contains("REASONING"), "{text}");
    }
    assert_eq!(review["agent"]["harness"], "fake");
    assert_eq!(review["reviewed"], r.s.run.as_str());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_review_runs_beside_the_human_and_says_the_same_everywhere() {
    let r = reviewed(&[]).await;
    let (_, offer) = r.review(Method::GET, "", None).await;
    assert_eq!(offer["refused"], "agent_working", "{offer}");
    let (status, error) = r.review(Method::POST, "", Some(json!({}))).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["error"]["code"], "agent_working");
    r.is_ready().await;

    let (_, offer) = r.review(Method::GET, "", None).await;
    assert_eq!(offer["refused"], Value::Null, "{offer}");
    assert_eq!(offer["files"]["all"], 1);
    assert_eq!(offer["reviewer"]["harness"], "fake");
    assert_eq!(offer["cost"], Value::Null);
    let before = r.task().await;
    assert_eq!(before["column"], "to_review");

    let (review, reviewer) = r.asks(json!({})).await;
    let now = r.task().await;
    assert_eq!(now["column"], "in_progress", "{now}");
    assert_eq!(now["agent_review"], review);
    let kanban = r.s.service.get("/kanban").await.to_string();
    assert!(kanban.contains(review["execution"].as_str().unwrap()));
    // It is no work of the task.
    let runs = format!("/projects/{PROJECT}/tasks/{}/executions", r.s.task);
    let runs = r.s.service.get(&runs).await;
    assert_eq!(runs.as_array().unwrap().len(), 1, "{runs}");
    // Reading while it works is possible: the gate still waits.
    assert!(r.guide().await["request"].is_string());
    let (status, error) = r.review(Method::POST, "", Some(json!({}))).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["error"]["code"], "review_running");

    answers(&reviewer, 10_000).await;
    let review = r.ends("done").await;
    assert_eq!(r.task().await["column"], "to_review");
    assert_eq!(review["opinion"], "changes_requested");
    assert_eq!(review["summary"], "Three remarks.");
    assert_eq!(review["criteria"][0]["passed"], false);
    let titles = review["remarks"].as_array().unwrap().iter();
    let titles: Vec<_> = titles.map(|r| &r["title"]).collect();
    assert_eq!(titles, ["Accents", "No greeting", "A name"]);
    // Nothing became a point by itself.
    assert_eq!(points(&r.s.service, &r.s.task).await.len(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_remark_to_fix_goes_with_the_refusal_and_comes_back_answered() {
    let mut r = reviewed(&[]).await;
    r.is_ready().await;
    let (_, reviewer) = r.asks(json!({})).await;
    answers(&reviewer, 10_000).await;
    let review = r.ends("done").await;
    let ids = [remark(&review, "Accents"), remark(&review, "No greeting")];
    for wrong in [json!([]), json!([9]), json!([ids[0], ids[0]])] {
        let (status, error) = r.decides(json!({ "ids": wrong, "action": "fix" })).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(error["error"]["code"], "invalid_remarks");
    }
    let light =
        json!({ "ids": [remark(&review, "A name")], "action": "dismiss", "reason": " No " });
    let (status, decided) = r.decides(light).await;
    assert_eq!(status, StatusCode::OK, "{decided}");
    assert_eq!(decided["sent"], Value::Null);

    let (status, decided) = r.decides(json!({ "ids": ids, "action": "fix" })).await;
    assert_eq!(status, StatusCode::OK, "{decided}");
    assert_eq!(decided["sent"], "review");
    let sent = decided["points"].as_array().unwrap();
    assert_eq!(sent.len(), 2);
    let handled = decided["review"]["handled"].as_array().unwrap();
    let dismissed = json!({ "kind": "dismissed", "reason": "No" });
    assert_eq!(handled[0]["outcome"], dismissed);
    assert_eq!(handled[1]["outcome"]["point"], sent[0]);
    let (status, error) = r.decides(json!({ "ids": ids, "action": "fix" })).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["error"]["code"], "remarks_handled");

    r.lead = r.s.puppets.wait("lead", 1).await;
    let told = r.lead.prompts().join("\n");
    assert!(told.contains("Accents") && told.contains("src/search.ts"));
    assert!(!told.contains("A name"), "{told}");
    let first = sent[0].as_u64().unwrap();
    wait_state(&r.s, first, "doing").await;
    r.says(&r.lead, first, "done", "Fixed.").await;
    assert_eq!(point(&r.s, first).await["state"], "to_check");
    let second = sent[1].as_u64().unwrap();
    r.says(&r.lead, second, "done", "Prints.").await;
    // One in a row: the correction asks for no other review.
    r.completes().await;
    let task = r.task().await;
    assert_eq!(task["agent_review"]["state"]["kind"], "done", "{task}");
    assert_eq!(r.s.puppets.count("reviewer"), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_remark_kept_waits_and_one_fixed_after_the_end_starts_from_the_work() {
    let r = reviewed(&[]).await;
    r.is_ready().await;
    let (_, reviewer) = r.asks(json!({})).await;
    answers(&reviewer, 10_000).await;
    let review = r.ends("done").await;
    // The human accepts the work, then changes their mind.
    r.approves().await;
    let keep = json!({ "ids": [remark(&review, "A name")], "action": "keep_as_points" });
    let (_, kept) = r.decides(keep).await;
    assert_eq!(kept["sent"], Value::Null, "{kept}");
    let kept = kept["points"][0].as_u64().unwrap();
    assert_eq!(point(&r.s, kept).await["state"], "available");

    let fix = json!({ "ids": [remark(&review, "Accents")], "action": "fix" });
    let (status, decided) = r.decides(fix).await;
    assert_eq!(status, StatusCode::OK, "{decided}");
    assert_eq!(decided["sent"], "launch");
    let run = decided["execution"].as_str().unwrap();
    assert_ne!(run, r.s.run);
    let lead = r.s.puppets.wait("lead", 1).await;
    assert!(lead.prompts().join("\n").contains("Accents"));
    let file = r.env.worktree_of(run).join("src/search.ts");
    assert_eq!(std::fs::read_to_string(file).unwrap().trim(), "find");
}

/// The service stops between the point and what says the remark became one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_remark_cut_after_its_point_makes_no_second_one() {
    let r = reviewed(&[]).await;
    r.is_ready().await;
    let (_, reviewer) = r.asks(json!({})).await;
    answers(&reviewer, 10_000).await;
    let review = r.ends("done").await;
    let ids = [remark(&review, "Accents"), remark(&review, "A name")];
    let keep = json!({ "ids": [ids[0]], "action": "keep_as_points" });
    let (_, kept) = r.decides(keep).await;
    let kept = kept["points"][0].as_u64().unwrap();
    let Reviewed { env, mut s, .. } = r;
    s.service.crash();
    cut(&env.task_folder(&s.task).events(), |event| {
        event.to_string().contains("\"handled\"")
    });

    s.service = again(&env, &s.puppets);
    let task = format!("/tasks/{}", s.task);
    let handled = s.service.get(&task).await["agent_review"]["handled"].clone();
    assert_eq!(handled, json!([]));
    // Its words changed meanwhile: it is still the point of this remark.
    add(&s.service, &s.task, "Accents, everywhere", Some(kept)).await;
    let fix = json!({ "ids": ids, "action": "fix" });
    let path = format!("{task}/agent-review/remarks");
    let (status, decided) = s.service.call(Method::POST, &path, Some(fix)).await;
    assert_eq!(status, StatusCode::OK, "{decided}");
    assert_eq!(decided["points"][0], kept, "{decided}");
    assert_eq!(decided["sent"], "review");
    assert_eq!(points(&s.service, &s.task).await.len(), 2);
    let outcome = &decided["review"]["handled"][0]["outcome"];
    assert_eq!(*outcome, json!({ "kind": "point", "point": kept }));
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_review_stops_or_fails_and_the_task_comes_back() {
    let r = reviewed(&[]).await;
    r.is_ready().await;
    let (status, error) = r.review(Method::DELETE, "", None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["error"]["code"], "no_review_running");

    r.asks(json!({})).await;
    let (status, review) = r.review(Method::DELETE, "", None).await;
    assert_eq!(status, StatusCode::OK, "{review}");
    assert_eq!(review["state"]["kind"], "stopped");
    assert_eq!(r.task().await["column"], "to_review");

    // An answer nobody can read, twice.
    let (_, reviewer) = r.asks(json!({})).await;
    let wrong = json!({ "verdict": "approve", "comments": "", "remarks": [{ "severity": "huge", "title": "T" }] });
    reviewer.refused("submit_verdict", wrong.clone()).await;
    reviewer.refused("submit_verdict", wrong).await;
    reviewer.end_turn();
    let review = r.ends("failed").await;
    assert_eq!(review["state"]["reason"]["kind"], "invalid_answer");
    assert_eq!(r.task().await["column"], "to_review");

    // It leaves without a word, asked twice.
    let (_, reviewer) = r.asks(json!({})).await;
    reviewer.end_turn();
    wait_for("it is asked again", || async {
        (reviewer.prompts().len() > 1).then_some(())
    })
    .await;
    reviewer.end_turn();
    let review = r.ends("failed").await;
    assert_eq!(review["state"]["reason"]["kind"], "no_verdict");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_decision_of_the_human_stops_the_review_and_so_does_a_close() {
    let mut r = reviewed(&[]).await;
    r.is_ready().await;
    r.asks(json!({})).await;
    r.sends_back(json!({ "message": "Again", "points": [] }))
        .await;
    r.ends("stopped").await;
    r.completes().await;
    r.approves().await;
    r.asks(json!({})).await;
    let path = format!("/tasks/{}/close", r.s.task);
    let (status, error) = r.s.service.call(Method::POST, &path, None).await;
    assert!(status.is_success(), "{error}");
    let task = r.task().await;
    assert_eq!(task["agent_review"]["state"]["kind"], "stopped", "{task}");
    assert_eq!(task["column"], "done");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_review_cut_by_a_stop_of_the_service_says_so() {
    let r = reviewed(&[]).await;
    r.is_ready().await;
    r.asks(json!({})).await;
    let Reviewed { env, s, .. } = r;
    s.service.crash();
    let service = env.start();
    let task = service.get(&format!("/tasks/{}", s.task)).await;
    let state = &task["agent_review"]["state"];
    assert_eq!(state["kind"], "failed", "{task}");
    assert_eq!(state["reason"]["kind"], "interrupted");
    // The run asks for its review again behind the start of the service.
    wait_for("the task to wait for the human again", || async {
        let task = service.get(&format!("/tasks/{}", s.task)).await;
        (task["column"] == "to_review").then_some(())
    })
    .await;
    service.shutdown();
}

/// Git waits for a program of the project: the other commands of the task do not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_changes_to_review_are_read_without_holding_the_task() {
    let r = reviewed(&[]).await;
    r.is_ready().await;
    git(&r.dir(), &["config", "filter.slow.clean", "sleep 20; cat"]);
    r.write(".gitattributes", "slow.txt filter=slow\n");
    r.write("slow.txt", "slow\n");
    let review = r.asks(json!({}));
    let other = async {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        let asked = std::time::Instant::now();
        add(&r.s.service, &r.s.task, "Bigger logo", None).await;
        asked.elapsed()
    };
    let (_, waited) = tokio::join!(review, other);
    assert!(waited < std::time::Duration::from_secs(10), "{waited:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_price_is_said_from_three_known_reviews() {
    let r = reviewed(&[]).await;
    r.is_ready().await;
    for (n, tokens) in [40_000, 90_000, 60_000].into_iter().enumerate() {
        let (_, cost) = r.review(Method::GET, "/cost", None).await;
        assert_eq!(cost, Value::Null, "after {n}");
        let (review, reviewer) = r.asks(json!({ "scope": "all" })).await;
        answers(&reviewer, tokens).await;
        wait_for("its end", || async {
            let now = r.task().await["agent_review"].clone();
            let same = now["execution"] == review["execution"];
            (same && now["state"]["kind"] == "done").then_some(())
        })
        .await;
    }
    let (_, cost) = r.review(Method::GET, "/cost", None).await;
    let known = json!({ "low": 41_000, "high": 91_000, "samples": 3 });
    assert_eq!(cost, known);
    let (_, other) = r
        .review(Method::GET, "/cost?harness=fake&model=opus", None)
        .await;
    assert_eq!(other, Value::Null);
    let at_launch = format!("/projects/{PROJECT}/agent-review");
    let at_launch = r.s.service.get(&at_launch).await;
    assert_eq!(at_launch["on"], false, "{at_launch}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_review_asked_at_the_launch_starts_once_the_work_is_ready() {
    let mut r = reviewed(&[]).await;
    r.is_ready().await;
    let path = format!("/projects/{PROJECT}/tasks/{}/executions", r.s.task);
    let body = json!({ "orchestration": "reviewed", "agent_review": true });
    let run = r.s.service.post(&path, body).await;
    r.s.run = run["id"].as_str().unwrap().to_owned();
    r.lead = r.s.puppets.wait("lead", 1).await;
    let option = format!("/projects/{PROJECT}/agent-review");
    assert_eq!(r.s.service.get(&option).await["on"], true);
    assert_eq!(r.s.puppets.count("reviewer"), 0);

    r.is_ready().await;
    let reviewer = r.s.puppets.wait("reviewer", 0).await;
    answers(&reviewer, 10_000).await;
    let review = r.ends("done").await;
    assert_eq!(review["automatic"], true);
    assert_eq!(review["reviewed"], r.s.run.as_str());

    // Corrected: the human asks for the next one, nobody else.
    let fix = json!({ "ids": [remark(&review, "Accents")], "action": "fix" });
    let (status, error) = r.decides(fix).await;
    assert_eq!(status, StatusCode::OK, "{error}");
    r.lead = r.s.puppets.wait("lead", 2).await;
    let sent = id(&points(&r.s.service, &r.s.task).await[0]);
    r.says(&r.lead, sent, "done", "Fixed.").await;
    r.completes().await;
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert_eq!(r.s.puppets.count("reviewer"), 1);
    assert_eq!(r.task().await["column"], "to_review");
}

/// Remarks are numbered from 1 in each review: the numbers of an older one name other remarks.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_screen_that_shows_an_older_review_decides_nothing() {
    let r = reviewed(&[]).await;
    r.is_ready().await;
    let (first, reviewer) = r.asks(json!({})).await;
    answers(&reviewer, 10_000).await;
    r.ends("done").await;
    let (second, reviewer) = r.asks(json!({})).await;
    let old = first["execution"].as_str().unwrap();
    let new = second["execution"].as_str().unwrap();
    let stop = |run: &str| format!("?review={run}");
    let (status, error) = r.review(Method::DELETE, &stop(old), None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "review_changed");

    answers(&reviewer, 10_000).await;
    r.ends("done").await;
    for action in ["fix", "keep_as_points", "dismiss"] {
        let body = json!({ "ids": [1], "action": action, "review": old });
        let (status, error) = r.decides(body).await;
        assert_eq!(status, StatusCode::CONFLICT, "{error}");
        assert_eq!(error["error"]["code"], "review_changed");
    }
    assert_eq!(r.task().await["agent_review"]["handled"], json!([]));
    assert_eq!(points(&r.s.service, &r.s.task).await.len(), 0);
    let body = json!({ "ids": [1], "action": "dismiss", "review": new });
    let (status, error) = r.decides(body).await;
    assert_eq!(status, StatusCode::OK, "{error}");
    let (status, error) = r.review(Method::DELETE, &stop(new), None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["error"]["code"], "no_review_running");
    let (third, _) = r.asks(json!({})).await;
    let third = third["execution"].as_str().unwrap();
    let (status, review) = r.review(Method::DELETE, &stop(third), None).await;
    assert_eq!(status, StatusCode::OK, "{review}");
    assert_eq!(review["state"]["kind"], "stopped");
}

/// Neither the button of a run that was cut nor a message starts the reviewer again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_review_cut_by_a_stop_never_goes_on() {
    let r = reviewed(&[]).await;
    r.is_ready().await;
    let (review, _) = r.asks(json!({})).await;
    let run = review["execution"].as_str().unwrap().to_owned();
    let Reviewed { env, mut s, .. } = r;
    s.service.crash();
    s.service = again(&env, &s.puppets);
    let before = s.puppets.count("reviewer");
    let agents = s.service.get(&format!("/executions/{run}/agents")).await;
    let agent = agents["agents"][0]["id"].as_str().unwrap();
    let message = format!("/executions/{run}/sessions/{agent}/messages");
    for (path, body) in [
        (message, Some(json!({ "text": "Go on" }))),
        (format!("/executions/{run}/resume"), None),
    ] {
        let (status, error) = s.service.call(Method::POST, &path, body).await;
        assert_eq!(status, StatusCode::CONFLICT, "{path}: {error}");
        assert_eq!(error["error"]["code"], "review_over");
    }
    assert_eq!(s.puppets.count("reviewer"), before);
    s.service.shutdown();
}

/// The corrections start from what was not committed: the snapshot of it goes with its run.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_snapshot_the_corrections_start_from_goes_with_the_task() {
    let r = reviewed(&[]).await;
    r.is_ready().await;
    let (_, reviewer) = r.asks(json!({})).await;
    answers(&reviewer, 10_000).await;
    r.ends("done").await;
    r.approves().await;
    let (status, decided) = r.decides(json!({ "ids": [1], "action": "fix" })).await;
    assert_eq!(status, StatusCode::OK, "{decided}");
    assert_eq!(decided["sent"], "launch");
    let refs = || git_out(&r.env.repo, &["for-each-ref", "refs/honeypot/"]);
    assert!(refs().contains("agent-review"), "{}", refs());
    r.s.puppets.wait("lead", 1).await;
    let task = format!("/tasks/{}", r.s.task);
    let preview = r.s.service.get(&format!("{task}/deletion")).await;
    let path = format!("{task}?confirm={}", preview["token"].as_str().unwrap());
    let (status, error) = r.s.service.call(Method::DELETE, &path, None).await;
    assert!(status.is_success(), "{error}");
    assert_eq!(refs(), "");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn several_agents_review_together_with_the_words_of_the_human() {
    let r = reviewed(&[]).await;
    r.is_ready().await;
    let on = |model: &str| json!({ "harness": "fake", "model": model, "effort": "high" });
    let many: Vec<Value> = (0..6).map(|n| on(&format!("m{n}"))).collect();
    let (status, error) = r
        .review(Method::POST, "", Some(json!({ "readers": many })))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{error}");
    assert_eq!(error["error"]["code"], "too_many_reviewers");

    // The same one twice counts once.
    let body = json!({
        "readers": [on("one"), on("two"), on("one")],
        "instructions": "  Look at the accents.  ",
    });
    let (review, first) = r.asks(body).await;
    let second = r.s.puppets.wait("reviewer", 1).await;
    let readers = review["readers"].as_array().unwrap();
    assert_eq!(readers.len(), 2, "{review}");
    assert_eq!(readers[1]["agent"]["model"], "two");
    assert_eq!(readers[1]["agent"]["effort"], "high");
    assert_eq!(review["instructions"], "Look at the accents.");
    for reviewer in [&first, &second] {
        let told = reviewer.prompts().join("\n");
        assert!(told.contains("Look at the accents."), "{told}");
    }

    // The review goes on until the last one.
    answers(&first, 10_000).await;
    wait_for("the first opinion", || async {
        let task = r.task().await;
        let left = task["agent_review"]["readers"].as_array()?.iter();
        (left.filter(|one| one["state"]["kind"] == "running").count() == 1).then_some(())
    })
    .await;
    assert_eq!(r.task().await["agent_review"]["state"]["kind"], "running");
    answers(&second, 10_000).await;
    let review = r.ends("done").await;
    let remarks = review["remarks"].as_array().unwrap();
    assert_eq!(remarks.len(), 6);
    let mut ids: Vec<u64> = remarks.iter().map(|r| r["id"].as_u64().unwrap()).collect();
    ids.sort_unstable();
    assert_eq!(ids, [1, 2, 3, 4, 5, 6]);

    // One decision on the remarks of both.
    let all = json!({ "action": "dismiss", "ids": ids, "review": review["execution"] });
    let (status, decided) = r.decides(all).await;
    assert_eq!(status, StatusCode::OK, "{decided}");

    // A stop ends all of them.
    let (_, _) = r.asks(json!({ "readers": [on("one"), on("two")] })).await;
    let (status, review) = r.review(Method::DELETE, "", None).await;
    assert_eq!(status, StatusCode::OK, "{review}");
    assert_eq!(review["state"]["kind"], "stopped");
}
