//! The code an agent of another machine starts from: two services, each with its own copy, and
//! an online repository between them. Nothing goes from one to the other but words.

use std::path::{Path, PathBuf};
use std::process::Command;

use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::common::{Env, PROJECT, Running, git};

const ORIGIN: &str = "git.example/acme/app";

pub fn git_out(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

fn commit(dir: &Path, name: &str) -> String {
    std::fs::write(dir.join(name), name).unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", name]);
    git_out(dir, &["rev-parse", "HEAD"])
}

/// An online repository reached through a program that stands for `ssh`.
struct Site {
    dir: TempDir,
}

impl Site {
    /// `online`, with the commits of `from`.
    fn new(from: &Path) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let bare = dir.path().join("acme/app.git");
        std::fs::create_dir_all(&bare).unwrap();
        git(&bare, &["init", "-q", "--bare", "-b", "main"]);
        std::fs::write(
            dir.path().join("ssh.sh"),
            "[ \"$1\" = -G ] && exit 1\n\
             cd \"$(dirname \"$0\")\"\n\
             if [ -e closed ]; then echo 'Permission denied (publickey).' >&2; exit 255; fi\n\
             for last; do :; done\n\
             eval \"$(echo \"$last\" | sed \"s#'/#'./#\")\"\n",
        )
        .unwrap();
        let site = Self { dir };
        site.serve(from);
        git(from, &["push", "-q", "origin", "main"]);
        git(from, &["fetch", "-q", "origin"]);
        site
    }

    /// Makes `copy` a copy of the online repository.
    fn serve(&self, copy: &Path) {
        let script = self.dir.path().join("ssh.sh");
        let script = script.display().to_string().replace('\\', "/");
        git(
            copy,
            &["config", "core.sshCommand", &format!("sh '{script}'")],
        );
        let url = "ssh://git@git.example/acme/app.git";
        git(copy, &["remote", "add", "origin", url]);
    }

    fn close(&self) {
        std::fs::write(self.dir.path().join("closed"), "").unwrap();
    }
}

/// The PC of the human and the machine of the agent, both on the same commit.
struct Two {
    pc: Env,
    there: Env,
    site: Site,
}

impl Two {
    fn new() -> Self {
        let (pc, there) = (Env::new(), Env::new());
        let site = Site::new(&pc.repo);
        site.serve(&there.repo);
        git(&there.repo, &["fetch", "-q", "origin"]);
        git(&there.repo, &["reset", "-q", "--hard", "origin/main"]);
        Self { pc, there, site }
    }
}

fn question() -> Value {
    json!({ "projects": [PROJECT], "orchestration": "fake-flow", "again": true })
}

fn branch<'a>(repo: &'a Value, name: &str) -> &'a Value {
    let branches = repo["branches"].as_array().unwrap();
    branches.iter().find(|b| b["name"] == name).unwrap()
}

fn start(code: &Value) -> Value {
    json!({ "orchestration": "fake-flow", "code": code })
}

async fn try_start(service: &Running, task: &str, body: Value) -> (StatusCode, Value) {
    let path = format!("/projects/{PROJECT}/tasks/{task}/executions");
    service.call(Method::POST, &path, Some(body)).await
}

fn run_dir(env: &Env, run: &Value) -> PathBuf {
    env.worktree_of(run["id"].as_str().unwrap())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_commit_of_this_pc_reaches_the_agent_through_the_online_repository_only() {
    let two = Two::new();
    let (pc, there) = (two.pc.start(), two.there.start());
    let old = git_out(&two.there.repo, &["rev-parse", "HEAD"]);
    let new = commit(&two.pc.repo, "mine");
    std::fs::write(two.pc.repo.join("draft"), "draft").unwrap();

    let remote = there.post("/code", question()).await["repos"][0].clone();
    assert_eq!(remote["origin"], ORIGIN);
    assert_eq!(remote["online"]["state"], "reached");
    assert_eq!(remote["main"], "main");
    assert_eq!(branch(&remote, "main")["online"]["id"], *old);

    let ask =
        json!({ "origins": [{ "origin": "GIT.example/Acme/App", "copy": old }], "again": true });
    let here = pc.post("/code/here", ask.clone()).await["repos"][0].clone();
    assert_eq!(here["changed_files"], 1);
    assert_eq!(here["missing"], 0);
    let main = branch(&here, "main");
    assert_eq!((&main["ahead"], &main["behind"]), (&json!(1), &json!(0)));
    assert_eq!(main["commits"][0]["title"], "mine");

    // Not online yet: the other machine cannot start from it, and nothing is created.
    let task = there.new_task("Work").await;
    let code = json!([{ "repo": "app", "branch": "main", "commit": new }]);
    let (status, refused) = try_start(&there, &task, start(&code)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{refused}");
    assert_eq!(refused["error"]["code"], "code_not_found");
    assert_eq!(refused["error"]["branch"], "main");

    pc.post(
        "/code/push",
        json!({ "project": PROJECT, "repo": "app", "branch": "main", "commit": new }),
    )
    .await;
    let (status, run) = try_start(&there, &task, start(&code)).await;
    assert_eq!(status, StatusCode::CREATED, "{run}");
    let dir = run_dir(&two.there, &run);
    assert!(dir.join("mine").exists());
    assert!(!dir.join("draft").exists(), "what is not committed stays");
    let copy = git_out(&two.there.repo, &["rev-parse", "HEAD"]);
    assert_eq!(copy, old, "the copy of the machine did not move");

    let here = pc.post("/code/here", ask).await["repos"][0].clone();
    assert_eq!(here["missing"], 1);
    assert_eq!(branch(&here, "main")["ahead"], 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_machine_without_access_says_what_git_said() {
    let two = Two::new();
    let there = two.there.start();
    two.site.close();
    let repo = there.post("/code", question()).await["repos"][0].clone();
    assert_eq!(repo["online"]["state"], "refused");
    assert_eq!(repo["online"]["why"], "Permission denied (publickey)");
    assert_eq!(repo["head"]["title"], "initial");

    let task = there.new_task("Work").await;
    let code = json!([{ "repo": "app", "branch": "main", "commit": "a".repeat(40) }]);
    let (_, refused) = try_start(&there, &task, start(&code)).await;
    assert_eq!(refused["error"]["code"], "fetch_failed");
    // From the code already there, it starts.
    let (status, _) = try_start(&there, &task, start(&json!([]))).await;
    assert_eq!(status, StatusCode::CREATED);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_launch_planned_later_keeps_the_commit_shown() {
    let two = Two::new();
    let there = two.there.start();
    let shown = commit(&two.pc.repo, "shown");
    git(&two.pc.repo, &["push", "-q", "origin", "main"]);
    let task = there.new_task("Later").await;
    let path = format!("/projects/{PROJECT}/tasks/{task}/schedule");
    let plan = json!({
        "at": "2090-01-01T08:00:00Z",
        "orchestration": "fake-flow",
        "code": [{ "repo": "app", "branch": "main", "commit": shown }],
    });
    let (status, view) = there.call(Method::PUT, &path, Some(plan.clone())).await;
    assert_eq!(status, StatusCode::OK, "{view}");
    assert_eq!(view["scheduled"]["code"][0]["commit"], *shown);

    // The branch goes on, and the online repository no longer answers.
    commit(&two.pc.repo, "later");
    git(&two.pc.repo, &["push", "-q", "origin", "main"]);
    two.site.close();
    let mut now = plan;
    now["at"] = json!("2020-01-01T08:00:00Z");
    there.call(Method::PUT, &path, Some(now)).await;
    let run = crate::common::wait_for("the planned launch", || async {
        let runs = there
            .get(&format!("/projects/{PROJECT}/tasks/{task}/executions"))
            .await;
        runs.as_array().unwrap().first().cloned()
    })
    .await;
    let dir = run_dir(&two.there, &run);
    assert!(dir.join("shown").exists());
    assert!(!dir.join("later").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_chosen_commit_needs_a_worktree_and_a_known_repository() {
    let two = Two::new();
    let there = two.there.start();
    let task = there.new_task("Work").await;
    let head = git_out(&two.there.repo, &["rev-parse", "HEAD"]);
    let mut body = start(&json!([{ "repo": "app", "branch": "main", "commit": head }]));
    body["mode"] = json!("current_branch");
    let (_, refused) = try_start(&there, &task, body).await;
    assert_eq!(refused["error"]["code"], "code_needs_worktree");
    let other = start(&json!([{ "repo": "other", "branch": "main", "commit": head }]));
    let (_, refused) = try_start(&there, &task, other).await;
    assert_eq!(refused["error"]["code"], "unknown_repo");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_project_is_known_by_its_online_repositories() {
    let two = Two::new();
    let alone = Env::new();
    let (there, alone) = (two.there.start(), alone.start());
    for service in [&there, &alone] {
        service
            .new_task("A project is added with its first task")
            .await;
    }
    let known = json!([{ "project": PROJECT, "repos": [{ "name": "app", "origin": ORIGIN }] }]);
    assert_eq!(there.get("/origins").await, known);
    let unknown = json!([{ "project": PROJECT, "repos": [{ "name": "app", "origin": null }] }]);
    assert_eq!(alone.get("/origins").await, unknown);

    let repo = alone.post("/code", question()).await["repos"][0].clone();
    assert_eq!(repo["online"]["state"], "none");
    let ask = json!({ "origins": [{ "origin": ORIGIN }] });
    assert_eq!(alone.post("/code/here", ask).await["repos"], json!([]));
}
