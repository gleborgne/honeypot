//! Runs that agents start inside their task (§8, `start_run`): the service finds the recipe,
//! enforces the limits, gives back the run a key already has, and stops the runs of a run
//! that is over.
//!
//! The agents are puppets: test sessions that hold their turn open while the test calls
//! the engine's MCP server with their session token, as a real harness would. Never a
//! real LLM.

#![allow(clippy::unwrap_used)]

mod common;
#[path = "common/puppet.rs"]
mod puppet;

use std::sync::Arc;

use common::*;
use honeypot_core::HarnessKind;
use honeypot_engine::HarnessRegistry;
use honeypot_service::{HarnessSetup, ServiceConfig};
use puppet::{Puppet, Puppets};
use reqwest::Method;
use serde_json::{Value, json};

/// Another project, with its own repository.
const OTHER: &str = "api";

const LEAD: &str = "name: lead\nharness: fake\ninstructions: You lead the work.\n";

const TEAM: &str = r#"
name: team
steps:
  - id: build
    type: supervised
    supervisor: lead
    allowed_agents: [fake-analyst]
"#;

// ---------------------------------------------------------------------------
// Fixture
// ---------------------------------------------------------------------------

/// Writes the lead agent, the supervised orchestration and the other project.
fn setup(env: &Env) {
    std::fs::write(env.root.join("agents/lead.yaml"), LEAD).unwrap();
    std::fs::write(env.root.join("orchestrations/team.yaml"), TEAM).unwrap();
    let repo = env.tmp.path().join("api-repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("README.md"), "api\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "initial"]);
    let dir = env.root.join("projects").join(OTHER);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("project.yaml"),
        format!(
            "name: API\nrepos:\n  - name: api\n    path: '{}'\ndefault_orchestration: {ORCHESTRATION}\n",
            repo.display().to_string().replace('\\', "/")
        ),
    )
    .unwrap();
}

fn config(env: &Env, puppets: &Puppets) -> ServiceConfig {
    let mut config = env.config();
    let mut registry = HarnessRegistry::new();
    registry.register(HarnessKind::Fake, Arc::new(puppets.clone()));
    config.harnesses = HarnessSetup::Custom(registry);
    config
}

struct Setup {
    service: Running,
    puppets: Puppets,
    task: String,
    /// The run of the lead.
    run: String,
}

/// A running service, and a task whose supervised run is started.
async fn start(env: &Env) -> Setup {
    setup(env);
    let puppets = Puppets::default();
    let service = Running::start(config(env, &puppets));
    let task = service.new_task("Ship the login").await;
    service.post("/projects", json!({ "id": OTHER })).await;
    let run = service
        .post(
            &format!("/projects/{PROJECT}/tasks/{task}/executions"),
            json!({ "orchestration": "team" }),
        )
        .await;
    Setup {
        service,
        puppets,
        task,
        run: run["id"].as_str().unwrap().to_owned(),
    }
}

fn part(key: &str) -> Value {
    json!({
        "key": key,
        "title": format!("Part {key}"),
        "prompt": "Add the /auth route.",
        "orchestration": ORCHESTRATION,
    })
}

fn run_id(started: &Value) -> String {
    started["run_id"].as_str().unwrap().to_owned()
}

/// The answer that approves the plan of `run`.
async fn approve(service: &Running, run: &str) {
    let request = wait_for("the review of the run", || async {
        service.get("/inbox").await["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["execution"] == run)
            .cloned()
    })
    .await;
    assert_eq!(request["origin"]["title"], "Part auth");
    service
        .post(
            &format!("/inbox/{}/answer", request["request"].as_str().unwrap()),
            json!({ "kind": "approve" }),
        )
        .await;
}

/// The writer of the plan does its work.
async fn write_plan(dev: &Puppet) {
    dev.ok(
        "write_artifact",
        json!({ "name": "plan.md", "content": "1. Print hello" }),
    )
    .await;
    dev.end_turn();
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_of_an_agent_belongs_to_the_same_task() {
    let env = Env::new();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;

    let started = lead.ok("start_run", part("auth")).await;
    assert_eq!(started["existing"], false, "{started}");
    let child = run_id(&started);
    let dev = s.puppets.wait("fake-analyst", 0).await;
    let prompt = wait_for("the prompt", || async { dev.prompts().first().cloned() }).await;
    assert!(prompt.contains("Add the /auth route."), "{prompt}");
    let artifacts = env.folder_of(&child).run_artifacts(&child.as_str().into());
    let statement = std::fs::read_to_string(artifacts.join("task.md")).unwrap();
    assert!(statement.contains("> # Ship the login"), "{statement}");

    // One task, whose latest run is still the one of the human.
    let tasks = s.service.get("/tasks").await;
    assert_eq!(tasks.as_array().unwrap().len(), 1, "{tasks}");
    let path = format!("/tasks/{}", s.task);
    let task = s.service.get(&path).await;
    assert_eq!(task["latest_execution"], s.run.as_str());
    assert_eq!(task["executions"].as_array().unwrap().len(), 2);
    let view = s.service.get(&format!("/executions/{child}")).await;
    assert_eq!(view["origin"]["execution"], s.run.as_str());
    assert_eq!(view["origin"]["agent"], "lead-1");
    assert_eq!(view["origin"]["key"], "auth");
    let view = s.service.get(&format!("/executions/{}", s.run)).await;
    assert!(view["origin"].is_null());
    assert_eq!(view["runs"][0]["id"], child.as_str());

    // The same key never starts two runs.
    let again = lead.ok("start_run", part("auth")).await;
    assert_eq!(again["existing"], true);
    assert_eq!(run_id(&again), child);

    // A run that waits for the human makes the whole task wait.
    write_plan(&dev).await;
    wait_for("the task waits", || async {
        (s.service.get(&path).await["status"] == "waiting_review").then_some(())
    })
    .await;
    approve(&s.service, &child).await;
    s.service.wait_for_status(&child, "succeeded").await;
    assert_eq!(s.service.get(&path).await["status"], "running");
    let done = lead.ok("start_run", part("auth")).await;
    assert_eq!(run_id(&done), child);

    // Cancelling the run stops those of its agents; a cancelled one can start again.
    let second = run_id(&lead.ok("start_run", part("docs")).await);
    s.puppets.wait("fake-analyst", 1).await;
    s.service
        .post(&format!("/executions/{second}/cancel"), json!({}))
        .await;
    s.service.wait_for_status(&second, "cancelled").await;
    let third = run_id(&lead.ok("start_run", part("docs")).await);
    assert_ne!(third, second);
    s.service
        .post(&format!("/executions/{}/cancel", s.run), json!({}))
        .await;
    s.service.wait_for_status(&third, "cancelled").await;
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_service_checks_the_project_the_recipe_and_the_limits() {
    let env = Env::new();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;

    let unknown = json!({ "key": "a", "prompt": "Do it.", "orchestration": "nope" });
    let error = lead.refused("start_run", unknown).await;
    assert!(error.contains("nope"), "{error}");
    // The demo project has no default recipe.
    let error = lead
        .refused("start_run", json!({ "key": "a", "prompt": "Do it." }))
        .await;
    assert!(error.contains(ORCHESTRATION), "{error}");

    // Only the projects the human linked to the task.
    let other = json!({ "key": "api", "prompt": "Do it.", "project": OTHER });
    let error = lead.refused("start_run", other.clone()).await;
    assert!(error.contains("not linked"), "{error}");
    let (status, _) = s
        .service
        .call(
            Method::PUT,
            &format!("/tasks/{}/projects", s.task),
            Some(json!({ "projects": [PROJECT, OTHER] })),
        )
        .await;
    assert!(status.is_success());
    let started = lead.ok("start_run", other).await;
    assert_eq!(started["orchestration"], ORCHESTRATION);
    let view = s
        .service
        .get(&format!("/executions/{}", run_id(&started)))
        .await;
    assert_eq!(view["project"], OTHER);
    let repos = view["workspace"]["repos"].as_array().unwrap();
    assert_eq!(repos.len(), 1, "{repos:?}");
    assert_eq!(repos[0]["name"], "api");

    // Two levels below the run of the human, no more.
    let nested = |key: &str| json!({ "key": key, "prompt": "Lead it.", "orchestration": "team" });
    lead.ok("start_run", nested("one")).await;
    let below = s.puppets.wait("lead", 1).await;
    below.ok("start_run", nested("two")).await;
    let deepest = s.puppets.wait("lead", 2).await;
    let error = deepest.refused("start_run", nested("three")).await;
    assert!(error.contains("nested"), "{error}");

    // Ten runs in all: three are there.
    for n in 0..7 {
        lead.ok("start_run", part(&format!("p{n}"))).await;
    }
    let error = below.refused("start_run", part("more")).await;
    assert!(error.contains("10 runs"), "{error}");
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn after_a_restart_the_same_key_goes_on_with_the_interrupted_run() {
    let env = Env::new();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    let child = run_id(&lead.ok("start_run", part("auth")).await);
    s.puppets.wait("fake-analyst", 0).await;
    let (puppets, run) = (s.puppets, s.run);
    s.service.crash();

    let service = Running::start(config(&env, &puppets));
    service.wait_for_status(&run, "interrupted").await;
    service.wait_for_status(&child, "interrupted").await;
    service
        .post(&format!("/executions/{run}/resume"), json!({}))
        .await;
    let lead = puppets.wait("lead", 1).await;
    let prompt = wait_for("the supervisor prompt", || async {
        lead.prompts().first().cloned()
    })
    .await;
    assert!(prompt.contains("Runs after the restart"), "{prompt}");
    assert!(prompt.contains("\"key\": \"auth\""), "{prompt}");

    let again = lead.ok("start_run", part("auth")).await;
    assert_eq!(again["existing"], true);
    assert_eq!(run_id(&again), child);
    let dev = puppets.wait("fake-analyst", 1).await;
    assert_eq!(dev.resume.as_deref(), Some("puppet-fake-analyst"));
    let prompt = wait_for("the prompt", || async { dev.prompts().first().cloned() }).await;
    assert!(prompt.contains("just restarted"), "{prompt}");
    write_plan(&dev).await;
    approve(&service, &child).await;
    service.wait_for_status(&child, "succeeded").await;
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn after_a_restart_the_agents_of_a_step_go_on_in_place() {
    let env = Env::new();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    let spawn =
        |key: &str, task: &str| json!({ "profile": "fake-analyst", "key": key, "task": task });
    let first = lead.ok("spawn_agent", spawn("audit", "Audit it.")).await;
    let audit = s.puppets.wait("fake-analyst", 0).await;
    audit.end_turn();
    lead.ok("wait_agent", json!({ "agent_id": first["agent_id"] }))
        .await;
    let second = lead.ok("spawn_agent", spawn("fix", "Fix it.")).await;
    s.puppets.wait("fake-analyst", 1).await;
    // Work that nobody committed yet, and a parent that waits for its agent.
    let draft = env.worktree_of(&s.run).join("draft.txt");
    std::fs::write(&draft, "half done").unwrap();
    lead.end_turn();
    let agents = format!("/executions/{}/agents", s.run);
    wait_for("the lead sleeps", || async {
        let rows = s.service.get(&agents).await;
        rows.to_string().contains("asleep").then_some(())
    })
    .await;
    let (puppets, run) = (s.puppets, s.run);
    s.service.crash();

    let service = Running::start(config(&env, &puppets));
    service.wait_for_status(&run, "interrupted").await;
    service
        .post(&format!("/executions/{run}/resume"), json!({}))
        .await;
    // Only the agent that had work left opens its session again.
    let fix = puppets.wait("fake-analyst", 2).await;
    assert_eq!(fix.resume.as_deref(), Some("puppet-fake-analyst"));
    let prompt = wait_for("the prompt", || async { fix.prompts().first().cloned() }).await;
    assert!(prompt.contains("just restarted"), "{prompt}");
    assert_eq!(std::fs::read_to_string(&draft).unwrap(), "half done");
    assert_eq!(puppets.count("lead"), 1, "the lead still sleeps");
    fix.end_turn();

    // Its parent wakes up in its own session, and finds the same agents.
    let lead = puppets.wait("lead", 1).await;
    assert_eq!(lead.resume.as_deref(), Some("puppet-lead"));
    let prompt = wait_for("the wake-up", || async { lead.prompts().first().cloned() }).await;
    let id = second["agent_id"].as_str().unwrap();
    assert!(prompt.contains(id), "{prompt}");
    for (key, spawned) in [("audit", &first), ("fix", &second)] {
        let again = lead.ok("spawn_agent", spawn(key, "Again.")).await;
        assert_eq!(again["existing"], true, "{again}");
        assert_eq!(again["agent_id"], spawned["agent_id"]);
    }
    let report = lead
        .ok("read_result", json!({ "agent_id": first["agent_id"] }))
        .await;
    assert!(report.to_string().contains("Done."), "{report}");
    assert_eq!(puppets.count("fake-analyst"), 3, "nothing is done twice");
    lead.ok("complete_step", json!({ "summary": "All good." }))
        .await;
    lead.end_turn();
    service.wait_for_status(&run, "succeeded").await;
    assert_eq!(std::fs::read_to_string(&draft).unwrap(), "half done");
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn after_a_restart_an_agent_whose_conversation_is_lost_starts_again_from_the_files() {
    let env = Env::new();
    let s = start(&env).await;
    s.puppets.wait("lead", 0).await;
    let (puppets, run) = (s.puppets, s.run);
    s.service.crash();
    puppets.lose_sessions();

    let service = Running::start(config(&env, &puppets));
    service.wait_for_status(&run, "interrupted").await;
    service
        .post(&format!("/executions/{run}/resume"), json!({}))
        .await;
    let lead = puppets.wait("lead", 1).await;
    assert_eq!(lead.resume, None);
    let prompt = wait_for("the prompt", || async { lead.prompts().first().cloned() }).await;
    assert!(prompt.contains("# Task: Ship the login"), "{prompt}");
    assert!(prompt.contains("your conversation is lost"), "{prompt}");
    lead.ok("complete_step", json!({ "summary": "All good." }))
        .await;
    lead.end_turn();
    service.wait_for_status(&run, "succeeded").await;
    service.shutdown();
}
