//! The places of a task through the API: their git state, their files, and the actions of the
//! human. Real temporary git repositories, fake harness only.

use std::path::Path;
use std::process::Command;

use crate::common::*;
use futures_util::StreamExt;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;

/// The agent waits for a permission: it stays live.
const WAITING: &str = r#"
turns:
  - events:
      - { type: permission_requested, request_id: p1, tool: Bash, input: { command: "npm test" } }
"#;

fn git_out(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn with_identity(repo: &Path) {
    git(repo, &["config", "user.name", "Ada"]);
    git(repo, &["config", "user.email", "ada@example.com"]);
}

async fn refused(
    service: &Running,
    method: Method,
    path: &str,
    body: Value,
) -> (StatusCode, String) {
    let body = (method != Method::GET).then_some(body);
    let (status, error) = service.call(method, path, body).await;
    let code = error["error"]["code"].as_str().unwrap_or_default();
    (status, code.to_owned())
}

/// The merges and the pull requests in the thread of the task.
async fn deliveries(service: &Running, task: &str) -> Vec<Value> {
    let thread = service.get(&format!("/tasks/{task}/thread")).await;
    let entries = thread["entries"].as_array().unwrap();
    let found = entries.iter().filter(|e| e["kind"] == "delivered");
    found.map(|e| e["work"].clone()).collect()
}

/// The path of the first place of that kind.
fn place(task: &str, places: &Value, kind: &str) -> String {
    let places = places["places"].as_array().unwrap();
    let place = places.iter().find(|p| p["kind"] == kind).unwrap();
    format!("/tasks/{task}/places/{}", place["id"].as_str().unwrap())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_human_commits_pushes_and_merges() {
    let env = Env::new();
    with_identity(&env.repo);
    let service = Running::start(env.config_with_script(WAITING));
    let task = service.new_task("Greet").await;
    let execution = service.run(&task).await;
    service.wait_for_inbox().await;
    let worktree = env.worktree_of(&execution);
    std::fs::write(worktree.join("hello.txt"), "hello\nworld\n").unwrap();

    let list = format!("/tasks/{task}/places");
    let places = service.get(&list).await;
    assert_eq!(places["places"].as_array().unwrap().len(), 2, "{places}");
    let (project, own) = (&places["places"][0], &places["places"][1]);
    assert_eq!(project["kind"], "project");
    assert_eq!(project["name"], "Demo");
    assert_eq!(project["project"], PROJECT);
    assert_eq!(project["git"]["branch"], "main");
    assert_eq!(project["git"]["agents"], json!([]));
    assert_eq!(own["kind"], "worktree");
    assert_eq!(own["git"]["branch"], env.branch_of(&execution).as_str());
    assert_eq!(own["git"]["main"], "main");
    assert_eq!(own["git"]["has_remote"], false);
    assert_eq!(own["git"]["agents"][0]["execution"], execution.as_str());
    assert_eq!(own["git"]["agents"].as_array().unwrap().len(), 1);
    assert_eq!(
        own["git"]["files"],
        json!([{ "path": "hello.txt", "change": "added", "added": 2, "removed": 0 }])
    );
    let path = own["path"].as_str().unwrap();
    assert!(!path.starts_with(r"\\?\") && Path::new(path).is_absolute());

    // Commit. The frame that refreshes the clients follows.
    let url = format!(
        "ws://{}/api/v1/events?token={}",
        service.addr, service.token
    );
    let (mut socket, _) = connect_async(url).await.unwrap();
    let at = place(&task, &places, "worktree");
    let commit = format!("{at}/commit");
    let post = Method::POST;
    let got = refused(&service, post.clone(), &commit, json!({ "message": "  " })).await;
    assert_eq!(
        got,
        (StatusCode::UNPROCESSABLE_ENTITY, "empty_message".into())
    );
    let got = refused(&service, post.clone(), &format!("{at}/merge"), json!({})).await;
    assert_eq!(got, (StatusCode::CONFLICT, "uncommitted_changes".into()));
    service
        .post(&commit, json!({ "message": "Say hello" }))
        .await;
    let got = refused(&service, post.clone(), &commit, json!({ "message": "x" })).await;
    assert_eq!(got, (StatusCode::CONFLICT, "nothing_to_commit".into()));
    tokio::time::timeout(TIMEOUT, async {
        while let Some(Ok(Message::Text(text))) = socket.next().await {
            let frame: Value = serde_json::from_str(text.as_str()).unwrap();
            if frame["type"] == "places_changed" {
                assert_eq!(frame["task"], task.as_str());
                return;
            }
        }
        panic!("the stream closed early");
    })
    .await
    .unwrap();
    let places = service.get(&list).await;
    let state = &places["places"][1]["git"];
    assert_eq!(state["files"], json!([]));
    assert_eq!(
        (&state["to_merge"], &state["unpushed"]),
        (&json!(1), &json!(1))
    );
    assert_eq!(state["commits"][0]["title"], "Say hello");
    assert_eq!(state["commits"][0]["author"], "Ada");
    assert_eq!(state["commits"][0]["pushed"], false);

    // Push.
    let push = format!("{at}/push");
    let got = refused(&service, post.clone(), &push, json!({})).await;
    assert_eq!(got, (StatusCode::CONFLICT, "no_remote".into()));
    let bare = env.tmp.path().join("remote.git");
    git(env.tmp.path(), &["init", "-q", "--bare", "remote.git"]);
    let url = bare.to_string_lossy().into_owned();
    git(&env.repo, &["remote", "add", "origin", &url]);
    service.post(&push, json!({})).await;
    let places = service.get(&list).await;
    assert_eq!(places["places"][1]["git"]["pushed"], 1);
    assert_eq!(places["places"][1]["git"]["commits"][0]["pushed"], true);

    // Merge, where main is checked out.
    let merge = format!("{at}/merge");
    std::fs::write(env.repo.join("draft.txt"), "x").unwrap();
    let got = refused(&service, post.clone(), &merge, json!({})).await;
    assert_eq!(got, (StatusCode::CONFLICT, "target_dirty".into()));
    std::fs::remove_file(env.repo.join("draft.txt")).unwrap();
    let on_main = format!("{}/merge", place(&task, &places, "project"));
    let got = refused(&service, post, &on_main, json!({})).await;
    assert_eq!(got, (StatusCode::CONFLICT, "on_main".into()));
    let merged = service.post(&merge, json!({})).await;
    assert_eq!(merged["kind"], "merged");
    assert_eq!(merged["commit"], git_out(&env.repo, &["rev-parse", "main"]));
    assert!(env.repo.join("hello.txt").is_file());
    let again = service.post(&merge, json!({})).await;
    assert_eq!(again, json!({ "kind": "up_to_date" }));
    // The task knows that its work is in the main branch, and stays open.
    let landed = |expected: Value| {
        let (service, task) = (&service, &task);
        wait_for("the work seen in main or not", move || {
            let expected = expected.clone();
            async move {
                let card = service.get(&format!("/tasks/{task}")).await;
                (card["glance"]["landed"] == expected).then_some(card)
            }
        })
    };
    let card = landed(json!("main")).await;
    assert_eq!(card["closed_at"], Value::Null);
    let delivered = deliveries(&service, &task).await;
    assert_eq!(delivered.len(), 1, "{delivered:?}");
    assert_eq!(delivered[0]["by"]["by"], "human");
    assert_eq!(delivered[0]["how"]["into"], "main");

    // Both sides change the same line.
    std::fs::write(env.repo.join("README.md"), "main\n").unwrap();
    git(&env.repo, &["commit", "-q", "-a", "-m", "main side"]);
    std::fs::write(worktree.join("README.md"), "task\n").unwrap();
    service
        .post(&commit, json!({ "message": "task side" }))
        .await;
    landed(Value::Null).await;
    let conflict = service.post(&merge, json!({})).await;
    assert_eq!(
        conflict,
        json!({ "kind": "conflict", "files": ["README.md"] })
    );
    assert!(git_out(&env.repo, &["status", "--porcelain"]).is_empty());
    // Solved and merged without HoneyPot, by an agent or in a terminal: seen all the same.
    let branch = git_out(&worktree, &["branch", "--show-current"]);
    git(
        &worktree,
        &["merge", "-q", "-X", "ours", "main", "-m", "solved"],
    );
    git(&env.repo, &["merge", "-q", &branch]);
    service.post(&format!("{at}/push"), json!({})).await;
    landed(json!("main")).await;
    let told = || {
        let (service, task) = (&service, &task);
        async move {
            let delivered = deliveries(service, task).await;
            (delivered.len() == 2).then_some(delivered)
        }
    };
    let delivered = wait_for("the merge told", told).await;
    assert_eq!(delivered[1]["branch"], branch);
    assert_eq!(delivered[1]["by"], Value::Null);
    service.shutdown();
}

/// The screens may show what was kept: what leaves the branch is always read again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn work_that_changed_since_it_was_shown_does_not_leave() {
    let env = Env::new();
    with_identity(&env.repo);
    let service = Running::start(env.config_with_script(WAITING));
    let task = service.new_task("Greet").await;
    let execution = service.run(&task).await;
    service.wait_for_inbox().await;
    let worktree = env.worktree_of(&execution);
    std::fs::write(worktree.join("hello.txt"), "hello\n").unwrap();
    git(&worktree, &["add", "-A"]);
    git(&worktree, &["commit", "-q", "-m", "hello"]);

    let list = format!("/tasks/{task}/places");
    let shown = |places: &Value| places["places"][1]["git"]["revision"].clone();
    let places = service.get(&list).await;
    let at = place(&task, &places, "worktree");
    let seen = shown(&places);
    // Nothing moved: the same code, from what was kept.
    assert_eq!(shown(&service.get(&list).await), seen);

    // A pull request goes through the same question: `publish.rs`.
    let merge = format!("{at}/merge");
    let leave = |seen: &Value| json!({ "seen": seen, "title": "Hello" });
    let changed = (StatusCode::CONFLICT, "work_changed".to_owned());
    let main = git_out(&env.repo, &["rev-parse", "main"]);
    let mut seen = seen;
    for (name, text) in [("hello.txt", "HELLO\n"), ("hello.txt", "Hello\n")] {
        std::fs::write(worktree.join(name), text).unwrap();
        let got = refused(&service, Method::POST, &merge, leave(&seen)).await;
        assert_eq!(got, changed);
        let now = shown(&service.get(&list).await);
        assert_ne!(now, seen);
        seen = now;
    }
    // A commit alone is a change too.
    git(&worktree, &["commit", "-q", "-a", "-m", "louder"]);
    let got = refused(&service, Method::POST, &merge, leave(&seen)).await;
    assert_eq!(got, changed);
    assert_eq!(git_out(&env.repo, &["rev-parse", "main"]), main);

    let seen = shown(&service.get(&list).await);
    let merged = service.post(&merge, leave(&seen)).await;
    assert_eq!(merged["kind"], "merged");
    assert_eq!(
        service.get(&list).await["places"][1]["git"]["to_merge"],
        json!(0)
    );
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_files_of_a_place_and_nothing_else() {
    let env = Env::new();
    let service = env.start();
    let task = service.new_task("Browse").await;
    let other = service.new_task("Other").await;
    let execution = service.run(&task).await;
    service.wait_for_inbox().await;
    let worktree = env.worktree_of(&execution);
    std::fs::create_dir_all(worktree.join("src/Deep")).unwrap();
    std::fs::create_dir_all(worktree.join("out")).unwrap();
    std::fs::write(worktree.join(".gitignore"), "out/\n").unwrap();
    std::fs::write(worktree.join("out/Greeting.o"), "x").unwrap();
    std::fs::write(worktree.join("src/greeting é.txt"), "hello\n").unwrap();
    std::fs::write(worktree.join("README.md"), "changed\n").unwrap();
    std::fs::write(env.tmp.path().join("secret.txt"), "secret").unwrap();

    let places = service.get(&format!("/tasks/{task}/places")).await;
    let at = place(&task, &places, "worktree");
    let folder = service.get(&format!("{at}/folder?path=")).await;
    let entries: Vec<(&str, bool, bool)> = folder["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                e["name"].as_str().unwrap(),
                e["is_dir"].as_bool().unwrap(),
                e["ignored"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        entries,
        [
            ("out", true, true),
            ("src", true, false),
            (".gitignore", false, false),
            ("README.md", false, false),
        ]
    );
    let folder = service.get(&format!("{at}/folder?path=src")).await;
    assert_eq!(folder["entries"][1]["path"], "src/greeting é.txt");
    let file = service
        .get(&format!("{at}/file?path=src%2Fgreeting%20%C3%A9.txt"))
        .await;
    assert_eq!(file, json!({ "kind": "text", "text": "hello\n" }));
    let file = service.get(&format!("{at}/file?path=none.txt")).await;
    assert_eq!(file, json!({ "kind": "missing" }));
    let diff = service.get(&format!("{at}/diff?path=README.md")).await;
    let diff = diff.as_str().unwrap();
    assert!(
        diff.contains("-demo") && diff.contains("+changed"),
        "{diff}"
    );
    let found = service
        .get(&format!("/tasks/{task}/files?query=GREET"))
        .await;
    let id = at.rsplit('/').next().unwrap();
    assert_eq!(
        found,
        json!({ "files": [{ "place": id, "path": "src/greeting é.txt" }] })
    );

    // Saved over the text that was read, and only over it.
    let url = format!("{at}/file?path=src%2Fgreeting%20%C3%A9.txt");
    let read = service.get(&url).await;
    let save = json!({ "was": read["text"], "text": "saved\r\n" });
    let (status, body) = service.call(Method::PUT, &url, Some(save.clone())).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(service.get(&url).await["text"], "saved\r\n");
    let got = refused(&service, Method::PUT, &url, save).await;
    assert_eq!(got, (StatusCode::CONFLICT, "file_changed".into()));
    let nul = json!({ "was": "saved\r\n", "text": "a\u{0}b" });
    let got = refused(&service, Method::PUT, &url, nul).await;
    assert_eq!(got.1, "file_not_text");
    // The largest text that can be read can be saved too.
    let long = "é\n".repeat(600_000);
    let save = json!({ "was": "saved\r\n", "text": long });
    let (status, _) = service.call(Method::PUT, &url, Some(save)).await;
    assert_eq!(status, StatusCode::OK);
    let save = json!({ "was": long, "text": read["text"] });
    let (status, _) = service.call(Method::PUT, &url, Some(save)).await;
    assert_eq!(status, StatusCode::OK);
    let climb = format!("{at}/file?path=..%2Fsecret.txt");
    let got = refused(
        &service,
        Method::PUT,
        &climb,
        json!({ "was": "", "text": "x" }),
    )
    .await;
    assert_eq!(got.1, "invalid_path");

    // Nothing outside, whatever the route.
    let outside = env.tmp.path().join("secret.txt");
    let outside = outside.to_string_lossy().replace('\\', "%2F");
    let climbs = "..%2F..%2F..%2F..%2F..%2F..%2Fsecret.txt";
    for path in [climbs, &outside, ".git", ".git%2Fconfig", "src%2F..%2F.."] {
        for what in ["folder", "file", "diff"] {
            let url = format!("{at}/{what}?path={path}");
            let got = refused(&service, Method::GET, &url, json!({})).await;
            let expected = (StatusCode::UNPROCESSABLE_ENTITY, "invalid_path".to_owned());
            assert_eq!(got, expected, "{url}");
        }
    }
    let not_found = |code: &str| (StatusCode::NOT_FOUND, code.to_owned());
    let get = Method::GET;
    let url = format!("{at}/folder?path=nowhere");
    let got = refused(&service, get.clone(), &url, json!({})).await;
    assert_eq!(got, not_found("unknown_folder"));

    // The worktree of a task is not a place of another one; the project they share is.
    let theirs = service.get(&format!("/tasks/{other}/places")).await;
    assert_eq!(theirs["places"].as_array().unwrap().len(), 1);
    assert_eq!(theirs["places"][0]["id"], places["places"][0]["id"]);
    for place in [id, "..", "%2E%2E%2F", "0000000000000000"] {
        let url = format!("/tasks/{other}/places/{place}/file?path=README.md");
        let (status, _) = refused(&service, get.clone(), &url, json!({})).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{url}");
    }
    let got = refused(&service, get, "/tasks/nope/places", json!({})).await;
    assert_eq!(got, not_found("unknown_task"));
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_closed_task_allows_edits_and_a_broken_place_says_so() {
    let env = Env::new();
    with_identity(&env.repo);
    let service = env.start();
    let task = service.new_task("Close me").await;
    let list = format!("/tasks/{task}/places");
    let places = service.get(&list).await;
    let at = place(&task, &places, "project");
    service
        .post(&format!("/tasks/{task}/close"), json!({}))
        .await;
    std::fs::write(env.repo.join("new.txt"), "x").unwrap();
    let save = json!({ "was": "x", "text": "y" });
    let url = format!("{at}/file?path=new.txt");
    let (status, body) = service.call(Method::PUT, &url, Some(save)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        std::fs::read_to_string(env.repo.join("new.txt")).unwrap(),
        "y"
    );
    assert!(service.get(&format!("/tasks/{task}")).await["closed_at"].is_string());
    let places = service.get(&list).await;
    assert_eq!(places["places"][0]["git"]["files"][0]["path"], "new.txt");

    std::fs::write(env.repo.join(".git/HEAD"), "nonsense").unwrap();
    let places = service.get(&list).await;
    assert!(places["places"][0]["git"]["error"].is_string(), "{places}");

    // Without git: the files are there all the same.
    std::fs::remove_dir_all(env.repo.join(".git")).unwrap();
    let places = service.get(&list).await;
    assert!(places["places"][0]["git"].is_null());
    let found = service.get(&format!("/tasks/{task}/files?query=new")).await;
    assert_eq!(found["files"][0]["path"], "new.txt");
    assert_eq!(service.get(&format!("{at}/diff?path=new.txt")).await, "");
    service.shutdown();
}
