//! What a review shows request by request: the code of each point, what belongs to none, and
//! what moved since the human agreed.

use std::path::PathBuf;

use crate::common::puppet::Puppet;
use crate::common::*;
use crate::documents::{Setup, launch, update};
use crate::points::{add, id, points};
use crate::points_sending::{at, send, wait_state};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

/// The review sends the corrections back to the supervisor.
const FLOW: &str = r#"
name: reviewed
steps:
  - id: build
    type: supervised
    supervisor: lead
    allowed_agents: [fake-analyst]
  - id: look
    type: human_gate
    kind: review
    on_reject: { goto: build }
"#;

/// An agent reads the work before the human.
const READ_FLOW: &str = r#"
name: reviewed
steps:
  - id: build
    type: supervised
    supervisor: lead
    allowed_agents: []
  - id: read
    type: agent
    agent: fake-analyst
  - id: look
    type: human_gate
    kind: review
    on_reject: { goto: build }
"#;

/// A run whose lead got points.
pub struct Reviewed {
    pub env: Env,
    pub s: Setup,
    pub lead: Puppet,
    pub ids: Vec<u64>,
}

pub async fn reviewed(titles: &[&str]) -> Reviewed {
    with(Env::new(), FLOW, titles).await
}

async fn with(env: Env, flow: &str, titles: &[&str]) -> Reviewed {
    launched(env, flow, titles, json!({ "orchestration": "reviewed" })).await
}

async fn launched(env: Env, flow: &str, titles: &[&str], body: Value) -> Reviewed {
    std::fs::write(env.root.join("orchestrations/reviewed.yaml"), flow).unwrap();
    let s = launch(&env, body).await;
    let lead = s.puppets.wait("lead", 0).await;
    for title in titles {
        add(&s.service, &s.task, title, None).await;
    }
    let ids: Vec<u64> = points(&s.service, &s.task).await.iter().map(id).collect();
    if !ids.is_empty() {
        assert_eq!(send(&s, &ids).await.0, StatusCode::OK);
        for id in &ids {
            wait_state(&s, *id, "doing").await;
        }
    }
    Reviewed { env, s, lead, ids }
}

impl Reviewed {
    pub fn dir(&self) -> PathBuf {
        self.env.worktree_of(&self.s.run)
    }

    pub fn write(&self, name: &str, text: &str) {
        let path = self.dir().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    async fn marked(&self) -> usize {
        let path = format!("/executions/{}/events", self.s.run);
        let events = self.s.service.get(&path).await.to_string();
        events.matches("\"point_marked\"").count()
    }

    /// The agent says it of a point; back once the code is kept.
    pub async fn says(&self, agent: &Puppet, point: u64, status: &str, note: &str) {
        let before = self.marked().await;
        let key = format!("task-points#{point}");
        agent.ok("update_item", update(&key, status, note)).await;
        wait_for("a snapshot", || async {
            (self.marked().await > before).then_some(())
        })
        .await;
    }

    /// The lead does a point: `file` is its code.
    pub async fn does(&self, point: u64, file: &str, text: &str) {
        self.says(&self.lead, point, "doing", "").await;
        self.write(file, text);
        self.says(&self.lead, point, "done", "Done.\n\nnpm test: 48 pass.")
            .await;
    }

    pub async fn completes(&self) {
        let done = json!({ "summary": "All good." });
        self.lead.ok("complete_step", done).await;
        self.lead.end_turn();
        self.waits().await;
    }

    pub async fn waits(&self) {
        let run = &self.s.run;
        self.s.service.wait_for_status(run, "waiting_review").await;
    }

    pub async fn guide(&self) -> Value {
        let path = format!("/executions/{}/review/guide", self.s.run);
        self.s.service.get(&path).await
    }

    pub async fn judge(&self, point: u64, good: bool, note: Option<&str>) {
        let body = json!({ "good": good, "note": note });
        let path = format!("/{point}/judge");
        let (status, body) = at(&self.s, Method::POST, &path, Some(body)).await;
        assert!(status.is_success(), "{body}");
    }

    /// Asks for corrections; back once the lead has them.
    pub async fn sends_back(&mut self, body: Value) {
        let mut body = body;
        body["request"] = self.guide().await["request"].clone();
        let before = self.s.puppets.count("lead");
        let (status, error) = at(&self.s, Method::POST, "/review", Some(body)).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{error}");
        self.lead = self.s.puppets.wait("lead", before).await;
    }

    pub async fn diff(&self, query: &[(&str, &str)]) -> (StatusCode, Value) {
        let query: Vec<String> = query.iter().map(|(k, v)| format!("{k}={v}")).collect();
        let path = format!("/executions/{}/diff?{}", self.s.run, query.join("&"));
        self.s.service.call(Method::GET, &path, None).await
    }
}

/// The request of a point.
pub fn of(guide: &Value, point: u64) -> &Value {
    let mut requests = guide["requests"].as_array().unwrap().iter();
    requests
        .find(|r| r["point"] == point)
        .unwrap_or_else(|| panic!("no point {point} in {guide}"))
}

pub fn order(guide: &Value) -> Vec<u64> {
    let requests = guide["requests"].as_array().unwrap().iter();
    requests.map(|r| r["point"].as_u64().unwrap()).collect()
}

fn paths(files: &Value) -> Vec<&str> {
    let files = files.as_array().unwrap().iter();
    files.map(|f| f["path"].as_str().unwrap()).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_request_shows_its_code_and_the_rest_is_apart() {
    let r = reviewed(&["Menu", "Escape"]).await;
    let (menu, escape) = (r.ids[0], r.ids[1]);
    r.does(menu, "src/menu.ts", "open\n").await;
    // Done without a word when it started: since the last snapshot of the run.
    r.write("src/keys.ts", "escape\n");
    r.says(&r.lead, escape, "done", "Escape closes it.").await;
    r.write("src/other.ts", "x\n");
    r.write("src/other.test.ts", "x\n");
    r.write("Cargo.lock", "x\n");
    r.completes().await;

    let guide = r.guide().await;
    assert_eq!(order(&guide), [menu, escape], "{guide}");
    assert_eq!(guide["again"], false);
    let first = of(&guide, menu);
    assert_eq!(first["state"], "to_check", "{guide}");
    assert_eq!(first["number"], 1);
    assert_eq!(first["proof"], "npm test: 48 pass.");
    assert_eq!(paths(&first["repos"][0]["files"]), ["src/menu.ts"]);
    let second = of(&guide, escape);
    assert_eq!(paths(&second["repos"][0]["files"]), ["src/keys.ts"]);
    let rest = &guide["rest"];
    assert_eq!(paths(&rest["core"]), ["src/other.ts"], "{rest}");
    assert_eq!(paths(&rest["tests"]), ["src/other.test.ts"]);
    assert_eq!(paths(&rest["generated"]), ["Cargo.lock"]);
    assert_eq!(guide["open_points"], json!([]));

    // Its diff, and only its diff.
    let code = &first["repos"][0];
    let (from, to) = (code["from"].as_str().unwrap(), code["to"].as_str().unwrap());
    let (status, diff) = r.diff(&[("from", from), ("to", to), ("repo", "app")]).await;
    assert_eq!(status, StatusCode::OK, "{diff}");
    let diff = diff.as_str().unwrap();
    assert!(diff.contains("+open") && !diff.contains("escape"), "{diff}");
    let (_, now) = r.diff(&[("from", from), ("path", "src/keys.ts")]).await;
    let now = now.as_str().unwrap();
    assert!(now.contains("+escape") && !now.contains("+open"), "{now}");
    for (query, code) in [
        (vec![("to", to)], "invalid_query"),
        (vec![("from", "main")], "invalid_query"),
        (vec![("from", from), ("repo", "nope")], "invalid_query"),
        (vec![("from", &*"a".repeat(40))], "code_gone"),
    ] {
        let (_, error) = r.diff(&query).await;
        assert_eq!(error["error"]["code"], code, "{query:?}: {error}");
    }

    let path = format!("/executions/{}/review/guide?request=other", r.s.run);
    let (status, error) = r.s.service.call(Method::GET, &path, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(error["error"]["code"], "unknown_request");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn points_that_advance_together_say_so() {
    let r = reviewed(&["Menu", "Escape"]).await;
    let (menu, escape) = (r.ids[0], r.ids[1]);
    r.says(&r.lead, menu, "doing", "").await;
    r.write("menu.ts", "open\n");
    r.says(&r.lead, escape, "doing", "").await;
    r.write("keys.ts", "escape\n");
    r.says(&r.lead, menu, "done", "Done.").await;
    r.says(&r.lead, escape, "done", "Done.").await;
    r.completes().await;
    let guide = r.guide().await;
    let first = of(&guide, menu);
    assert_eq!(first["mixed_with"], json!([escape]), "{guide}");
    assert_eq!(paths(&first["repos"][0]["files"]), ["keys.ts", "menu.ts"]);
    assert_eq!(of(&guide, escape)["mixed_with"], json!([menu]));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_second_review_asks_only_for_what_moved() {
    let mut r = reviewed(&["One", "Two", "Three", "Four", "Five"]).await;
    for (n, point) in r.ids.iter().enumerate() {
        r.does(*point, &format!("src/{n}.ts"), "first\n").await;
    }
    r.completes().await;
    let (stays, touched, again) = (r.ids[0], r.ids[1], r.ids[3]);
    for point in &r.ids {
        let note = (*point == again).then_some("still open");
        r.judge(*point, *point != again, note).await;
    }
    let guide = r.guide().await;
    assert_eq!(of(&guide, stays)["state"], "good", "{guide}");
    assert_eq!(of(&guide, again)["state"], "redo");
    // A request keeps its place during the review.
    assert_eq!(order(&guide), r.ids);

    r.sends_back(json!({ "message": "Almost." })).await;
    let prompt = r.lead.prompts().last().unwrap().clone();
    assert!(prompt.contains("still open"), "{prompt}");
    assert!(prompt.contains("Almost."), "{prompt}");
    r.does(again, "src/3.ts", "second\n").await;
    // In passing, the file of a request the human agreed to.
    r.write("src/1.ts", "changed\n");
    r.completes().await;

    let guide = r.guide().await;
    assert_eq!(guide["again"], true);
    let first = order(&guide);
    assert_eq!(first[..2], [again, touched], "{guide}");
    let moved = of(&guide, touched);
    assert_eq!(moved["state"], "to_check");
    let since = &moved["since_agreed"][0];
    assert_eq!(paths(&since["files"]), ["src/1.ts"], "{moved}");
    let redone = of(&guide, again);
    assert_eq!(
        (&redone["state"], &redone["round"], &redone["sent_back"]),
        (&json!("to_check"), &json!(2), &json!("still open"))
    );
    for point in [r.ids[0], r.ids[2], r.ids[4]] {
        assert_eq!(of(&guide, point)["state"], "unchanged", "{guide}");
    }
    assert_eq!(guide["rest"]["core"], json!([]), "{guide}");

    // Its revision is the one before the eyes: the point is good again, until something moves.
    r.judge(touched, true, None).await;
    assert_eq!(of(&r.guide().await, touched)["state"], "good");
    r.write("src/1.ts", "by hand\n");
    let guide = r.guide().await;
    assert_eq!(of(&guide, touched)["state"], "to_check");
    let rest = &guide["rest"]["core"][0];
    assert_eq!(
        (&rest["path"], &rest["by_hand"]),
        (&json!("src/1.ts"), &json!(true)),
        "{guide}"
    );
}

/// What the human said they saw, for the last round of a point.
async fn seen_of(r: &Reviewed, point: u64) -> Value {
    let point = crate::points_sending::point(&r.s, point).await;
    let round = point["rounds"].as_array().unwrap().last().unwrap().clone();
    round["opinion"]["seen"].clone()
}

/// A client that knows the id of a commit gets nothing out of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_code_of_another_branch_is_never_compared() {
    let r = reviewed(&["Menu"]).await;
    r.does(r.ids[0], "menu.ts", "open\n").await;
    r.completes().await;
    let other = {
        let repo = &r.env.repo;
        git(repo, &["checkout", "-q", "-b", "other"]);
        std::fs::write(repo.join("menu.ts"), "secret\n").unwrap();
        git(repo, &["add", "-A"]);
        git(repo, &["commit", "-q", "-m", "Other work"]);
        let mut show = std::process::Command::new("git");
        let out = show.args(["rev-parse", "HEAD"]).current_dir(repo).output();
        String::from_utf8(out.unwrap().stdout).unwrap()
    };
    let other = other.trim();
    let guide = r.guide().await;
    assert_eq!(of(&guide, r.ids[0])["state"], "to_check");
    for query in [
        vec![("from", other)],
        vec![
            (
                "from",
                of(&guide, r.ids[0])["repos"][0]["from"].as_str().unwrap(),
            ),
            ("to", other),
        ],
    ] {
        let (status, diff) = r.diff(&query).await;
        assert_eq!(status, StatusCode::CONFLICT, "{diff}");
        assert_eq!(diff["error"]["code"], "code_gone", "{diff}");
    }

    let judge = format!("/{}/judge", r.ids[0]);
    let good = json!({ "good": true, "seen": format!("{other}.none") });
    let (status, error) = at(&r.s, Method::POST, &judge, Some(good)).await;
    assert_eq!(status, StatusCode::OK, "{error}");
    assert_eq!(seen_of(&r, r.ids[0]).await, Value::Null);
    let guide = r.guide().await;
    let point = of(&guide, r.ids[0]);
    assert_eq!(point["state"], "to_check", "{guide}");
    assert!(!point.to_string().contains(other), "{point}");

    // The one of the review is kept, whatever changed since.
    let path = format!("/executions/{}/review", r.s.run);
    let shown = r.s.service.get(&path).await["revision"].clone();
    r.write("menu.ts", "closed\n");
    let good = json!({ "good": true, "seen": shown });
    let (status, error) = at(&r.s, Method::POST, &judge, Some(good)).await;
    assert_eq!(status, StatusCode::OK, "{error}");
    assert_eq!(seen_of(&r, r.ids[0]).await, shown);
    let guide = r.guide().await;
    let since = &of(&guide, r.ids[0])["since_agreed"][0];
    assert_eq!(paths(&since["files"]), ["menu.ts"], "{guide}");
    let ends = [
        ("from", since["from"].as_str().unwrap()),
        ("to", since["to"].as_str().unwrap()),
    ];
    let (status, diff) = r.diff(&ends).await;
    assert_eq!(status, StatusCode::OK, "{diff}");
    assert!(diff.as_str().unwrap().contains("+closed"), "{diff}");
}

/// Beside another run in the folder of the human, an approval may name any code: what it says
/// proves nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_approval_never_makes_the_code_of_another_branch_known() {
    let env = Env::new();
    let repo = env.repo.clone();
    git(&repo, &["checkout", "-q", "-b", "other"]);
    std::fs::write(repo.join("menu.ts"), "secret\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "Other work"]);
    let other = crate::code::git_out(&repo, &["rev-parse", "HEAD"]);
    let other = other.trim();
    git(&repo, &["checkout", "-q", "-"]);
    let here = |recipe: &str| json!({ "orchestration": recipe, "mode": "current_branch" });
    let r = launched(env, FLOW, &["Menu"], here("reviewed")).await;
    let task = r.s.service.new_task("Beside").await;
    let route = format!("/projects/{PROJECT}/tasks/{task}/executions");
    r.s.service.post(&route, here("agent:lead")).await;
    r.s.puppets.wait("lead", 1).await;
    r.says(&r.lead, r.ids[0], "doing", "").await;
    std::fs::write(repo.join("menu.ts"), "open\n").unwrap();
    r.says(&r.lead, r.ids[0], "done", "Done.").await;
    r.completes().await;

    let request = r.guide().await["request"].as_str().unwrap().to_owned();
    let path = format!("/executions/{}/requests/{request}/answer", r.s.run);
    let body = json!({ "kind": "approve", "seen": format!("{other}.none") });
    let (status, decided) = r.s.service.call(Method::POST, &path, Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{decided}");
    r.s.service.wait_for_status(&r.s.run, "succeeded").await;
    let point = crate::points_sending::point(&r.s, r.ids[0]).await;
    assert_eq!(point["state"], "good", "{point}");
    assert_eq!(seen_of(&r, r.ids[0]).await, Value::Null);
    let guide = r.guide().await;
    assert!(!guide.to_string().contains(other), "{guide}");
    let (status, diff) = r.diff(&[("from", other)]).await;
    assert_eq!(status, StatusCode::CONFLICT, "{diff}");
    assert_eq!(diff["error"]["code"], "code_gone", "{diff}");
}

/// Good, then its file changed: the approval is about the code of now.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_approval_agrees_again_to_what_changed() {
    let mut r = reviewed(&["One", "Two", "Three"]).await;
    for (n, point) in r.ids.iter().enumerate() {
        r.does(*point, &format!("src/{n}.ts"), "first\n").await;
    }
    r.completes().await;
    let (stays, touched, again) = (r.ids[0], r.ids[1], r.ids[2]);
    r.judge(stays, true, None).await;
    r.judge(touched, true, Some("Nice")).await;
    r.judge(again, false, Some("still open")).await;
    r.sends_back(json!({})).await;
    r.does(again, "src/2.ts", "second\n").await;
    r.write("src/1.ts", "changed\n");
    r.completes().await;
    let (agreed, before) = (seen_of(&r, stays).await, seen_of(&r, touched).await);

    let guide = r.guide().await;
    assert_eq!(of(&guide, touched)["state"], "to_check", "{guide}");
    let request = guide["request"].as_str().unwrap();
    let path = format!("/executions/{}/requests/{request}/answer", r.s.run);
    let body = json!({ "kind": "approve" });
    let (status, decided) = r.s.service.call(Method::POST, &path, Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{decided}");
    assert_eq!(decided, json!({ "accepted": 2 }));
    assert_eq!(seen_of(&r, stays).await, agreed, "nobody asked again");
    let now = seen_of(&r, touched).await;
    assert!(now.is_string() && now != before, "{now}");
    assert_eq!(now, seen_of(&r, again).await);
    let point = crate::points_sending::point(&r.s, touched).await;
    assert_eq!(point["rounds"][0]["opinion"]["note"], "Nice", "{point}");
}

/// Git waits for a program of the project: the other commands of the task do not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn reading_the_code_holds_nobody_back() {
    let r = reviewed(&["Menu"]).await;
    r.does(r.ids[0], "menu.ts", "open\n").await;
    git(&r.dir(), &["config", "filter.slow.clean", "sleep 40"]);
    r.write(".gitattributes", "slow.txt filter=slow\n");
    r.write("slow.txt", "slow\n");
    let judged = std::sync::atomic::AtomicBool::new(false);
    let judge = async {
        r.judge(r.ids[0], true, None).await;
        judged.store(true, std::sync::atomic::Ordering::SeqCst);
    };
    let other = async {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        add(&r.s.service, &r.s.task, "Bigger logo", None).await;
        assert!(!judged.load(std::sync::atomic::Ordering::SeqCst));
    };
    let _ = tokio::join!(judge, other);
    // Nothing says what they had before them.
    assert_eq!(seen_of(&r, r.ids[0]).await, Value::Null);
}

/// The human changes their mind while Git reads the code for their first opinion.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_opinion_never_replaces_a_newer_one() {
    let r = reviewed(&["Menu"]).await;
    r.does(r.ids[0], "menu.ts", "open\n").await;
    git(&r.dir(), &["config", "filter.slow.clean", "sleep 40"]);
    r.write(".gitattributes", "slow.txt filter=slow\n");
    r.write("slow.txt", "slow\n");
    let judge = format!("/{}/judge", r.ids[0]);
    let good = at(&r.s, Method::POST, &judge, Some(json!({ "good": true })));
    let refuse = async {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        r.judge(r.ids[0], false, Some("still open")).await;
    };
    let ((status, error), ()) = tokio::join!(good, refuse);
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "stale_points", "{error}");
    let point = crate::points_sending::point(&r.s, r.ids[0]).await;
    let opinion = &point["rounds"][0]["opinion"];
    assert_eq!(opinion["good"], false, "{point}");
    assert_eq!(opinion["note"], "still open", "{point}");
}

/// The points an approval finds good are read from the code before it holds the task.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_approval_compares_the_code_without_holding_the_task() {
    let r = reviewed(&["Menu"]).await;
    let menu = r.ids[0];
    r.does(menu, "menu.ts", "open\n").await;
    r.completes().await;
    r.judge(menu, true, None).await;
    // From now on Git waits for a file.
    let go = r.env.root.join("go");
    let wait = format!("while [ ! -f '{}' ]; do sleep 0.2; done; cat", go.display());
    let wait = wait.replace('\\', "/");
    git(&r.dir(), &["config", "filter.slow.clean", &wait]);
    std::fs::write(&go, "").unwrap();
    r.write(".gitattributes", "slow.txt filter=slow\n");
    r.write("slow.txt", "slow\n");
    let review = format!("/executions/{}/review", r.s.run);
    let review = r.s.service.get(&review).await;
    std::fs::remove_file(&go).unwrap();

    let request = review["request"].as_str().unwrap();
    let path = format!("/executions/{}/requests/{request}/answer", r.s.run);
    let body = json!({ "kind": "approve", "seen": review["revision"] });
    let approved = r.s.service.call(Method::POST, &path, Some(body));
    let other = async {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        let order = at(&r.s, Method::PUT, "/order", Some(json!({ "ids": [menu] })));
        let done = tokio::time::timeout(std::time::Duration::from_secs(15), order).await;
        std::fs::write(&go, "").unwrap();
        done.map(|(status, _)| status)
    };
    let ((status, decided), other) = tokio::join!(approved, other);
    assert!(status.is_success(), "{decided}");
    assert_eq!(other, Ok(StatusCode::NO_CONTENT), "it waited for Git");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_review_without_points_shows_the_files() {
    let r = reviewed(&[]).await;
    r.write("src/a.ts", "a\n");
    r.completes().await;
    r.write("mine.ts", "mine\n");
    let guide = r.guide().await;
    assert_eq!(guide["requests"], json!([]), "{guide}");
    assert_eq!(paths(&guide["rest"]["core"]), ["mine.ts", "src/a.ts"]);
    assert_eq!(guide["rest"]["core"][0]["by_hand"], true);
    assert!(guide["rest"]["core"][1].get("by_hand").is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lost_snapshot_says_so_and_the_refs_go_with_the_task() {
    let r = reviewed(&["Menu"]).await;
    r.does(r.ids[0], "menu.ts", "open\n").await;
    r.completes().await;
    let refs = || {
        let out = std::process::Command::new("git")
            .args(["for-each-ref", "--format=%(refname)", "refs/honeypot"])
            .current_dir(&r.env.repo)
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    let code = of(&r.guide().await, r.ids[0])["repos"][0].clone();
    let from = code["from"].as_str().unwrap().to_owned();
    assert!(refs().contains(&from), "{}", refs());
    git(&r.env.repo, &["update-ref", "-d", &from]);
    let guide = r.guide().await;
    let code = &of(&guide, r.ids[0])["repos"][0];
    assert_eq!(
        (&code["gone"], &code["files"]),
        (&json!(true), &json!([])),
        "{guide}"
    );
    // Nothing explains the file any more: it is in the rest.
    assert_eq!(paths(&guide["rest"]["core"]), ["menu.ts"]);
    let (status, error) = r.diff(&[("from", &from)]).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["error"]["code"], "code_gone");

    let close = format!("/tasks/{}/approve-and-close", r.s.task);
    let body = json!({ "request": guide["request"] });
    let (status, report) = r.s.service.call(Method::POST, &close, Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!((&report["accepted"], refs().as_str()), (&json!(1), ""));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_review_goes_on_after_a_restart() {
    let r = reviewed(&["Menu", "Escape"]).await;
    r.does(r.ids[0], "menu.ts", "open\n").await;
    r.does(r.ids[1], "keys.ts", "escape\n").await;
    r.completes().await;
    r.judge(r.ids[0], true, None).await;
    let before = r.guide().await;
    let Reviewed { env, s, .. } = r;
    let (task, run) = (s.task.clone(), s.run.clone());
    s.service.crash();
    let service = env.start();
    service.wait_for_status(&run, "waiting_review").await;
    let path = format!("/executions/{run}/review/guide");
    let after = service.get(&path).await;
    assert_eq!(after["requests"], before["requests"]);
    assert_eq!(after["rest"], before["rest"]);

    let close = format!("/tasks/{task}/approve-and-close");
    let body = json!({ "request": after["request"] });
    let (status, report) = service.call(Method::POST, &close, Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["accepted"], 1, "{report}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn several_repositories_each_have_their_code() {
    let env = Env::new();
    let web = env.tmp.path().join("web");
    std::fs::create_dir_all(&web).unwrap();
    git(&web, &["init", "-q", "-b", "main"]);
    std::fs::write(web.join("README.md"), "web\n").unwrap();
    git(&web, &["add", "-A"]);
    git(&web, &["commit", "-q", "-m", "initial"]);
    let project = env.root.join("projects").join(PROJECT).join("project.yaml");
    let mut text = std::fs::read_to_string(&project).unwrap();
    let path = web.display().to_string().replace('\\', "/");
    text.push_str(&format!("  - name: web\n    path: '{path}'\n"));
    std::fs::write(&project, text).unwrap();

    let r = with(env, FLOW, &["Both", "One"]).await;
    let web = r.dir().parent().unwrap().join("web");
    r.says(&r.lead, r.ids[0], "doing", "").await;
    r.write("a.ts", "a\n");
    std::fs::write(web.join("b.ts"), "b\n").unwrap();
    r.says(&r.lead, r.ids[0], "done", "Done.").await;
    r.says(&r.lead, r.ids[1], "doing", "").await;
    std::fs::write(web.join("c.ts"), "c\n").unwrap();
    r.says(&r.lead, r.ids[1], "done", "Done.").await;
    r.completes().await;

    let guide = r.guide().await;
    let both = of(&guide, r.ids[0])["repos"].as_array().unwrap();
    let names: Vec<&str> = both.iter().map(|c| c["repo"].as_str().unwrap()).collect();
    assert_eq!(names, ["app", "web"], "{guide}");
    let one = &of(&guide, r.ids[1])["repos"];
    assert_eq!(one.as_array().unwrap().len(), 1, "{one}");
    assert_eq!(paths(&one[0]["files"]), ["c.ts"]);
    let from = one[0]["from"].as_str().unwrap();
    let (_, error) = r.diff(&[("from", from)]).await;
    assert_eq!(error["error"]["code"], "invalid_query", "{error}");
    let (_, diff) = r.diff(&[("from", from), ("repo", "web")]).await;
    assert!(diff.as_str().unwrap().contains("+c"), "{diff}");
    // The same name in another repository is another file.
    r.judge(r.ids[1], true, None).await;
    r.write("c.ts", "mine\n");
    assert_eq!(of(&r.guide().await, r.ids[1])["state"], "good");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_opinion_of_an_agent_is_never_that_of_the_human() {
    let r = with(Env::new(), READ_FLOW, &["Menu"]).await;
    let menu = r.ids[0];
    let criteria = json!({ "success_criteria": ["It opens.", "It closes."] });
    let path = format!("/tasks/{}", r.s.task);
    let (status, body) = r.s.service.call(Method::PATCH, &path, Some(criteria)).await;
    assert!(status.is_success(), "{body}");
    r.does(menu, "menu.ts", "open\n").await;
    let done = json!({ "summary": "All good." });
    r.lead.ok("complete_step", done).await;
    r.lead.end_turn();
    let reader = r.s.puppets.wait("fake-analyst", 0).await;
    let verdict = json!({
        "verdict": "approve",
        "comments": "Reads well.",
        "criteria": [{ "id": 1, "passed": true, "points": [menu] }],
        "points": [{ "id": menu, "passed": true, "note": "Tried it." }],
    });
    reader.ok("submit_verdict", verdict).await;
    reader.end_turn();
    r.waits().await;

    let guide = r.guide().await;
    let request = of(&guide, menu);
    assert_eq!(request["state"], "to_check", "{guide}");
    assert_eq!(request["verdict"]["note"], "Tried it.");
    assert_eq!(request["criteria"], json!([1]));
    let criteria = &guide["criteria"];
    assert_eq!(criteria[0]["verdict"]["passed"], true, "{guide}");
    assert_eq!(criteria[0]["points"], json!([menu]));
    assert!(criteria[1].get("verdict").is_none(), "{guide}");
    let point = crate::points_sending::point(&r.s, menu).await;
    assert_eq!(point["state"], "to_check", "{point}");
}
