//! The open pull requests of the tasks: read, repaired by the agent of the task, sent.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use crate::common::puppet::Puppets;
use crate::common::*;
use honeypot_core::HarnessKind;
use honeypot_core::pull_request::{FailedTest, PullEnd, PullRemark, PullRequest, PullTests};
use honeypot_engine::{FakeGitHost, GitHostCall, HarnessRegistry};
use honeypot_service::HarnessSetup;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

const PULLS: &str = "/projects/demo/pulls";
const URL: &str = "https://github.com/acme/shop/pull/7";
const LEAD: &str = "name: lead\nharness: fake\ninstructions: Lead.\n";

struct Setup {
    service: Running,
    task: String,
    run: String,
    puppets: Puppets,
    site: Arc<FakeGitHost>,
    branch: String,
    worktree: std::path::PathBuf,
}

fn commit(dir: &Path, file: &str) -> String {
    std::fs::write(dir.join(file), "text\n").unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", file]);
    head(dir)
}

fn head(dir: &Path) -> String {
    let out = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(dir)
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

/// A task whose branch is online, and whose agent finished.
async fn setup(env: &Env) -> Setup {
    setup_read_every(env, Duration::from_millis(150)).await
}

async fn setup_read_every(env: &Env, every: Duration) -> Setup {
    std::fs::write(env.root.join("agents/lead.yaml"), LEAD).unwrap();
    let (puppets, site) = (Puppets::default(), Arc::new(FakeGitHost::new()));
    let mut config = env.config();
    let mut registry = HarnessRegistry::new();
    registry.register(HarnessKind::Fake, Arc::new(puppets.clone()));
    config.harnesses = HarnessSetup::Custom(registry);
    config.git_host = site.clone();
    // The test reads the site itself; the repairs are looked at every second.
    config.pulls_every = every;
    let service = Running::start(config);
    let task = service.new_task("Shortcuts").await;
    let runs = format!("/projects/{PROJECT}/tasks/{task}/executions");
    let run = service
        .post(&runs, json!({ "orchestration": "agent:lead" }))
        .await;
    let run = run["id"].as_str().unwrap().to_owned();
    puppets.wait("lead", 0).await.end_turn();
    let worktree = env.worktree_of(&run);
    let branch = env.branch_of(&run);
    commit(&worktree, "first.txt");
    let online = format!("refs/remotes/origin/{branch}");
    git(&worktree, &["update-ref", &online, "HEAD"]);
    Setup {
        service,
        task,
        run,
        puppets,
        site,
        branch,
        worktree,
    }
}

impl Setup {
    fn pull(&self, tests: PullTests, remarks: Vec<PullRemark>) {
        self.site.set_pulls(vec![PullRequest {
            number: 7,
            url: URL.into(),
            title: "Shortcuts".into(),
            branch: self.branch.clone(),
            target: "main".into(),
            head: head(&self.worktree),
            tests,
            remarks,
            ..PullRequest::default()
        }]);
    }

    async fn until(&self, what: &str, is: impl Fn(&Value) -> bool) -> Value {
        wait_for(what, || async {
            let all = self.service.get(PULLS).await;
            is(&all["pulls"][0]).then_some(all)
        })
        .await
    }

    /// The user closes the task: its code copy goes, its pull request is still open.
    async fn close(&self) {
        self.service.approve_and_close(&self.task, &self.run).await;
        assert!(self.is_closed().await);
        assert!(!self.worktree.exists());
    }

    async fn is_closed(&self) -> bool {
        let task = self.service.get(&format!("/tasks/{}", self.task)).await;
        task["closed_at"].is_string()
    }

    fn pushes(&self) -> usize {
        let calls = self.site.calls();
        let push = |c: &&GitHostCall| matches!(c, GitHostCall::Push(_));
        calls.iter().filter(push).count()
    }
}

fn failing() -> PullTests {
    PullTests::Failed {
        failed: vec![FailedTest {
            name: "build".into(),
            url: Some("https://ci/1".into()),
        }],
    }
}

fn remark(id: &str, trusted: bool) -> PullRemark {
    PullRemark {
        id: id.into(),
        author: "ana".into(),
        text: "Alt+D is taken.".into(),
        file: Some("keys.rs".into()),
        line: Some(3),
        trusted,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failing_test_goes_to_the_agent_and_its_repair_is_sent() {
    let env = Env::new();
    let s = setup(&env).await;
    s.pull(failing(), vec![]);
    let all = s.service.post(&format!("{PULLS}/refresh"), json!({})).await;
    assert_eq!(all["pulls"][0]["task_title"], "Shortcuts");
    assert_eq!(
        all["pulls"][0]["fix"],
        Value::Null,
        "nothing without the user"
    );
    tokio::time::sleep(Duration::from_millis(350)).await;
    assert_eq!(s.puppets.count("lead"), 1);

    let rules = json!({ "fix_tests": true, "fix_remarks": false });
    s.service
        .call(Method::PUT, &format!("{PULLS}/rules"), Some(rules))
        .await;
    let agent = s.puppets.wait("lead", 1).await;
    let prompt = agent.prompts().join("\n");
    assert!(prompt.contains("- build (https://ci/1)"), "{prompt}");
    assert!(prompt.contains("try 1 of 3") && prompt.contains("not the user speaking"));
    let (status, error) = s
        .service
        .call(
            Method::POST,
            &format!("{PULLS}/repair"),
            Some(json!({ "url": URL })),
        )
        .await;
    assert_eq!(
        (status, &error["error"]["code"]),
        (StatusCode::CONFLICT, &json!("already_repairing"))
    );
    tokio::time::sleep(Duration::from_millis(350)).await;
    assert_eq!(s.pushes(), 0, "the agent is still at work");

    commit(&s.worktree, "repair.txt");
    agent.end_turn();
    wait_for("the push", || async { (s.pushes() > 0).then_some(()) }).await;
    s.pull(PullTests::Running, vec![]);
    let all = s
        .until("the end of the repair", |p| p["fix"].is_null())
        .await;
    assert_eq!(all["pulls"][0]["tries"], 1);
    assert_eq!(all["pulls"][0]["trouble"], Value::Null);

    s.site.set_pulls(vec![]);
    let all = wait_for("one that is over goes", || async {
        let all = s.service.get(PULLS).await;
        let gone = all["pulls"].as_array().unwrap().is_empty();
        gone.then_some(all)
    })
    .await;
    assert_eq!(all["past"][0]["url"], URL, "its task keeps the trace of it");
    assert_eq!(
        all["past"][0]["end"],
        Value::Null,
        "the site did not say how"
    );
    s.site.end_pull(7, PullEnd::Merged);
    wait_for("how it ended", || async {
        let all = s.service.get(PULLS).await;
        (all["past"][0]["end"] == "merged").then_some(())
    })
    .await;
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pull_request_stays_on_its_task_once_it_is_over() {
    let env = Env::new();
    let s = setup(&env).await;
    // The agent made a branch of its own in the worktree.
    git(&s.worktree, &["switch", "-q", "-c", "keys"]);
    git(
        &s.worktree,
        &["update-ref", "refs/remotes/origin/keys", "HEAD"],
    );
    let pull = PullRequest {
        number: 8,
        url: URL.into(),
        title: "Keys".into(),
        branch: "keys".into(),
        target: "main".into(),
        head: head(&s.worktree),
        ..PullRequest::default()
    };
    s.site.set_pulls(vec![pull.clone()]);
    let refresh = format!("{PULLS}/refresh");
    let all = s.service.post(&refresh, json!({})).await;
    assert_eq!(all["pulls"][0]["task"], s.task, "{all}");

    // Its remote branch is no longer known here: nobody lists it, but it is open.
    git(
        &s.worktree,
        &["update-ref", "-d", "refs/remotes/origin/keys"],
    );
    let all = s.service.post(&refresh, json!({})).await;
    assert_eq!(all["pulls"][0]["number"], 8, "{all}");

    s.site.end_pull(8, PullEnd::Closed);
    let all = s.service.post(&refresh, json!({})).await;
    assert!(all["pulls"].as_array().unwrap().is_empty());
    let past = &all["past"][0];
    assert_eq!(
        (&past["task"], &past["title"], &past["end"]),
        (&json!(s.task), &json!("Keys"), &json!("closed"))
    );

    // Open again on the site: it is followed again, and told once.
    git(
        &s.worktree,
        &["update-ref", "refs/remotes/origin/keys", "HEAD"],
    );
    s.site.set_pulls(vec![pull]);
    let all = s.service.post(&refresh, json!({})).await;
    assert_eq!(all["pulls"][0]["number"], 8);
    assert!(all["past"].is_null(), "{all}");
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_click_gives_the_remarks_and_an_agent_that_does_nothing_is_said() {
    let env = Env::new();
    let s = setup(&env).await;
    s.pull(PullTests::Passed, vec![remark("1", false)]);
    let rules = json!({ "fix_tests": true, "fix_remarks": true });
    s.service
        .call(Method::PUT, &format!("{PULLS}/rules"), Some(rules))
        .await;
    s.service.post(&format!("{PULLS}/refresh"), json!({})).await;
    tokio::time::sleep(Duration::from_millis(350)).await;
    assert_eq!(s.puppets.count("lead"), 1, "a stranger wrote it");

    let ask = Some(json!({ "url": URL }));
    let (status, _) = s
        .service
        .call(Method::POST, &format!("{PULLS}/repair"), ask)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let agent = s.puppets.wait("lead", 1).await;
    let prompt = agent.prompts().join("\n");
    assert!(
        prompt.contains("ana on `keys.rs`, line 3:\n\n> Alt+D is taken."),
        "{prompt}"
    );
    agent.end_turn();
    let all = s
        .until("why nothing left", |p| !p["trouble"].is_null())
        .await;
    assert_eq!(all["pulls"][0]["trouble"], "nothing_changed");
    assert_eq!(s.pushes(), 0);
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_pull_request_of_a_closed_task_is_repaired_and_reopens_it() {
    for by_itself in [false, true] {
        let env = Env::new();
        let s = setup(&env).await;
        s.pull(failing(), vec![]);
        s.service.post(&format!("{PULLS}/refresh"), json!({})).await;
        s.close().await;
        tokio::time::sleep(Duration::from_millis(350)).await;
        assert!(s.is_closed().await, "nothing without the user");

        let (method, path, body) = if by_itself {
            let rules = json!({ "fix_tests": true, "fix_remarks": false });
            (Method::PUT, "rules", rules)
        } else {
            (Method::POST, "repair", json!({ "url": URL }))
        };
        let path = format!("{PULLS}/{path}");
        let (status, error) = s.service.call(method, &path, Some(body)).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{error}");
        let agent = s.puppets.wait("lead", 1).await;
        wait_for("the task is open again", || async {
            (!s.is_closed().await).then_some(())
        })
        .await;
        commit(&s.worktree, "repair.txt");
        agent.end_turn();
        wait_for("the push", || async { (s.pushes() > 0).then_some(()) }).await;
        s.service.shutdown();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pull_request_made_from_the_task_is_followed_at_once() {
    let env = Env::new();
    // The next turn is too far to be the one that finds it.
    let s = setup_read_every(&env, Duration::from_secs(3600)).await;
    let bare = env.repo.with_file_name("remote.git");
    let bare = bare.to_str().unwrap();
    git(&env.repo, &["init", "-q", "--bare", bare]);
    git(&env.repo, &["remote", "add", "origin", bare]);
    // The service reads the sites once after it starts: only then can nothing else find it.
    let started = || async {
        let all = s.service.get(PULLS).await;
        (!all["read_at"].is_null()).then_some(all)
    };
    let before = wait_for("the first reading", started).await;
    assert!(before["pulls"].as_array().unwrap().is_empty(), "{before}");
    s.pull(PullTests::Passed, Vec::new());

    let places = s.service.get(&format!("/tasks/{}/places", s.task)).await;
    let all = places["places"].as_array().unwrap();
    let place = all.iter().find(|p| p["kind"] == "worktree").unwrap();
    let id = place["id"].as_str().unwrap();
    let url = format!("/tasks/{}/places/{id}/pull-request", s.task);
    s.service.post(&url, json!({ "title": "Shortcuts" })).await;
    let all = s
        .until("the pull request", |pull| pull["number"] == 7)
        .await;
    assert_eq!(all["pulls"][0]["task"], s.task, "{all}");
    s.service.shutdown();
}
