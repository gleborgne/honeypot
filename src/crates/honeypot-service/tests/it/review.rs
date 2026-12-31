//! What a review shows: hand edits, and the changes since the last review.

use std::path::PathBuf;

use crate::common::*;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

const FLOW: &str = "
name: fake-flow
steps:
  - { id: spec, type: agent, agent: fake-analyst, input: task.md, output: plan.md }
  - id: plan-review
    type: human_gate
    kind: review
    show: plan.md
    on_reject: { goto: spec }
";

struct Lab {
    env: Env,
    service: Running,
    execution: String,
    task: String,
}

impl Lab {
    async fn new(flow: &str) -> Self {
        let env = Env::new();
        std::fs::write(env.root.join("orchestrations/fake-flow.yaml"), flow).unwrap();
        let service = env.start();
        let task = service.new_task("Look at me").await;
        let execution = service.run(&task).await;
        service.wait_for_inbox().await;
        Self {
            env,
            service,
            execution,
            task,
        }
    }

    fn dir(&self) -> PathBuf {
        self.env.worktree_of(&self.execution)
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.dir().join(name), text).unwrap();
    }

    async fn review(&self) -> Value {
        self.service
            .get(&format!("/executions/{}/review", self.execution))
            .await
    }

    async fn answer(&self, body: Value) -> (StatusCode, Value) {
        let request = self.review().await["request"].as_str().unwrap().to_owned();
        self.service
            .call(
                Method::POST,
                &format!("/inbox/{request}/answer"),
                Some(body),
            )
            .await
    }

    /// How many times a gate opened in the run. Read in the journal: a review is worked out with
    /// Git, too slow to be asked for again and again.
    async fn openings(&self) -> usize {
        let events = self
            .service
            .get(&format!("/executions/{}/events", self.execution))
            .await;
        events.to_string().matches("\"gate_opened\"").count()
    }

    async fn wait_for_opening(&self, after: usize) {
        wait_for("the gate to open again", || async {
            (self.openings().await > after).then_some(())
        })
        .await;
    }

    /// Asks for corrections with everything on the disk seen, and waits for the next review.
    async fn send_back(&self) {
        let first = self.review().await;
        let opened = self.openings().await;
        let (status, error) = self
            .answer(json!({
                "kind": "reject",
                "feedback": "Again.",
                "seen": first["revision"],
                "message": "Again.",
                "comments": [{
                    "path": "mine.txt",
                    "lines": { "side": "new", "start": 1, "end": 2 },
                    "code": "one\ntwo",
                    "text": "Why?",
                }],
            }))
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{error}");
        self.wait_for_opening(opened).await;
    }

    fn git(&self, args: &[&str]) {
        git(&self.dir(), args);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hand_edits_are_shown_and_an_answer_must_have_seen_them() {
    let lab = Lab::new(FLOW).await;
    let before = lab.review().await;
    assert_eq!(before["hand_edits"], json!([]), "{before}");
    assert_eq!(before["shared"], false);
    assert_eq!(before["puts_aside"], false);
    assert_eq!(before["last_review"], Value::Null);

    lab.write("mine.txt", "one\ntwo\n");
    let (status, error) = lab.answer(json!({ "kind": "approve" })).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["error"]["code"], "hand_edits");
    let (status, error) = lab
        .answer(json!({ "kind": "approve", "seen": before["revision"] }))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["error"]["code"], "code_changed");

    // The same for the call that also closes the task.
    let close = format!("/projects/{PROJECT}/tasks/{}/approve-and-close", lab.task);
    let request = before["request"].clone();
    let body = json!({ "request": request });
    let (status, error) = lab.service.call(Method::POST, &close, Some(body)).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["error"]["code"], "hand_edits");

    let now = lab.review().await;
    let file = &now["hand_edits"][0]["files"][0];
    assert_eq!(file["path"], "mine.txt", "{now}");
    assert_eq!(
        (&file["change"], &file["added"]),
        (&json!("added"), &json!(2))
    );
    let body = json!({ "request": request, "seen": now["revision"] });
    let (status, report) = lab.service.call(Method::POST, &close, Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{report}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_changes_since_the_last_review_come_with_its_comments() {
    let lab = Lab::new(FLOW).await;
    lab.write("mine.txt", "one\ntwo\n");
    lab.send_back().await;
    let review = lab.review().await;
    assert_eq!(review["hand_edits"], json!([]), "{review}");
    let last = &review["last_review"];
    assert_eq!(last["message"], "Again.");
    assert_eq!(last["comments"][0]["lines"]["end"], 2);
    assert_eq!(
        last["repos"],
        json!([{ "repo": "app", "base": "last_review" }])
    );
    assert_eq!(last["diff"], "", "nothing changed since");

    lab.write("mine.txt", "one\n2\n");
    let review = lab.review().await;
    let diff = review["last_review"]["diff"].as_str().unwrap();
    assert!(diff.contains("-two") && diff.contains("+2"), "{diff}");
    let all = lab
        .service
        .get(&format!("/executions/{}/diff", lab.execution))
        .await;
    assert!(all.as_str().unwrap().contains("+one"), "{all}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rebased_branch_or_a_lost_snapshot_shows_all_the_changes() {
    let lab = Lab::new(FLOW).await;
    lab.write("mine.txt", "one\n");
    lab.git(&["add", "-A"]);
    lab.git(&["commit", "-q", "-m", "mine"]);
    lab.send_back().await;
    // Same files, another commit: what a rebase leaves.
    lab.git(&["commit", "-q", "--amend", "-m", "mine, again"]);
    let last = lab.review().await["last_review"].clone();
    assert_eq!(last["repos"][0]["base"], "rewritten", "{last}");
    assert!(last["diff"].as_str().unwrap().contains("+one"), "{last}");

    let events = lab
        .service
        .get(&format!("/executions/{}/events", lab.execution))
        .await;
    let answered = (events["events"].as_array().or(events.as_array()))
        .expect("a list")
        .iter()
        .rev()
        .map(Value::to_string)
        .find(|event| event.contains("gate_answered"));
    let text = answered.expect("journaled");
    let refs = text.rfind("refs/honeypot/").expect("a mark");
    let name = text[refs..].split('"').next().unwrap();
    lab.git(&["update-ref", "-d", name]);
    let last = lab.review().await["last_review"].clone();
    assert_eq!(last["repos"][0]["base"], "gone", "{last}");
    assert!(last["diff"].as_str().unwrap().contains("+one"), "{last}");
    assert_eq!(last["comments"][0]["text"], "Why?");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_gate_that_takes_the_code_back_says_so() {
    let flow = format!("{FLOW}    rollback: true\n");
    let lab = Lab::new(&flow).await;
    assert_eq!(lab.review().await["leaves_code"], json!([]));
    lab.write("mine.txt", "one\n");
    let review = lab.review().await;
    assert_eq!(review["puts_aside"], true);
    assert_eq!(review["leaves_code"], review["hand_edits"]);

    // The human asks the agent something: the gate opens again, on the code of after.
    let path = format!(
        "/executions/{}/sessions/fake-analyst-1/messages",
        lab.execution
    );
    let opened = lab.openings().await;
    let body = json!({ "text": "Why?" });
    let (status, error) = lab.service.call(Method::POST, &path, Some(body)).await;
    assert!(status.is_success(), "{error}");
    lab.wait_for_opening(opened).await;
    let review = lab.review().await;
    assert!(review["revision"].is_string(), "{review}");
    assert_eq!(review["hand_edits"], json!([]), "{review}");
    // Nothing is new since, and yet the edits would leave the code.
    let leaves = &review["leaves_code"][0]["files"];
    assert_eq!(leaves[0]["path"], "mine.txt", "{review}");
    lab.write("later.txt", "two\n");
    let review = lab.review().await;
    let leaves = review["leaves_code"][0]["files"].as_array().unwrap();
    assert_eq!(leaves.len(), 2, "{review}");

    // They do, all of them, and what is out of the code is not announced again.
    lab.send_back().await;
    assert!(!lab.dir().join("mine.txt").exists());
    assert!(!lab.dir().join("later.txt").exists());
    assert_eq!(lab.review().await["leaves_code"], json!([]));
}
