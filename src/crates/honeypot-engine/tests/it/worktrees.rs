//! Named worktrees: agents that write at the same time each get their own copy of the code.

use std::path::Path;

use crate::common::*;
use honeypot_core::{ExecutionEvent, ExecutionId, ExecutionStatus, PermissionDecision, RequestId};
use honeypot_engine::release::{ReleaseOutcome, ReleaseRepo, ReleaseTarget, RiskKind};
use honeypot_engine::tools::{AgentId, RepoMerge, ToolError, ToolErrorCode, ToolResponse};
use honeypot_engine::{Caller, EngineEvent, ToolRequest, WorkspaceMode};
use tokio::sync::broadcast;

const SOLO: &str = r#"
name: solo
steps:
  - id: work
    type: agent
    agent: dev
"#;

/// Blocks on a permission, then reports. The other turns are for the results of its agents.
const ASKS: &str = r#"
turns:
  - events:
      - { type: permission_requested, request_id: p1, tool: Bash, input: { command: "npm test" } }
      - { type: message, text: "Report." }
  - events: [{ type: message, text: "Report 2." }]
  - events: [{ type: message, text: "Report 3." }]
  - events: [{ type: message, text: "Report 4." }]
"#;

async fn next_permission(
    rx: &mut broadcast::Receiver<EngineEvent>,
    id: &ExecutionId,
) -> (RequestId, AgentId) {
    next_journal(rx, id, |e| match e {
        ExecutionEvent::PermissionRequested { request, agent, .. } => {
            Some((request.clone(), AgentId::from(agent.as_str())))
        }
        _ => None,
    })
    .await
}

fn create(name: &str) -> ToolRequest {
    ToolRequest::CreateWorktree {
        name: name.into(),
        repos: Vec::new(),
        base: None,
    }
}

fn spawn_in(worktree: Option<&str>, key: &str) -> ToolRequest {
    ToolRequest::SpawnAgent {
        agent: "helper".into(),
        prompt: "help".into(),
        repo: None,
        key: Some(key.into()),
        label: None,
        worktree: worktree.map(str::to_owned),
        items: Vec::new(),
        optional: false,
        early_result: false,
        worker: false,
        runs_on: Default::default(),
    }
}

fn commit(dir: &Path, file: &str) {
    std::fs::write(dir.join(file), "work\n").unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", file]);
}

fn code(result: Result<ToolResponse, ToolError>) -> ToolErrorCode {
    result.unwrap_err().code
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn agents_get_their_own_copy_of_the_code() {
    let f = Fixture::new(&[("dev", ""), ("helper", "")], &[("solo", SOLO)], None);
    f.router.script("dev", ASKS);
    f.router.script("helper", ASKS);
    let mut rx = f.engine.subscribe();
    let handle = f.start("solo", WorkspaceMode::Worktree);
    let id = handle.id().clone();
    let tools = f.engine.tools();
    let (dev_request, dev) = next_permission(&mut rx, &id).await;
    let as_agent = |agent: &AgentId| Caller {
        execution: id.clone(),
        agent: agent.clone(),
    };
    let me = as_agent(&dev);
    let folder = f.folder_of(&id);
    let main = f.worktree(&id);

    // What is not committed would be missing: refused, and no trace of it.
    std::fs::write(main.join("draft.txt"), "draft").unwrap();
    assert_eq!(
        code(tools.call(&me, spawn_in(Some("new"), "a")).await),
        ToolErrorCode::Refused
    );
    assert!(handle.state().worktrees.is_empty());
    std::fs::remove_file(main.join("draft.txt")).unwrap();
    commit(&main, "base.txt");

    // Its own worktree starts from the last commit of its parent.
    let spawned = tools
        .call(&me, spawn_in(Some("new"), "query audit"))
        .await
        .unwrap();
    let ToolResponse::Spawned {
        agent: helper,
        existing: false,
        worktree: Some(name),
        branch: Some(branch),
        warning: None,
    } = spawned
    else {
        panic!("unexpected {spawned:?}");
    };
    assert_eq!(name, "query-audit");
    let copy = folder.worktree(&name).join("app");
    assert!(copy.join("base.txt").is_file());
    let (helper_request, asking) = next_permission(&mut rx, &id).await;
    assert_eq!(asking, helper);
    let session = &f.router.sessions_of("helper")[0];
    assert_eq!(session.spec.workdir, copy);
    // It can neither see nor write the copy of its parent.
    assert!(!session.spec.additional_dirs.contains(&main));
    assert!(session.prompts[0].contains(&branch));
    let state = handle.state();
    assert_eq!(state.worktrees.len(), 1);
    assert_eq!(state.worktrees[0].agent.as_deref(), Some("dev-1"));
    assert_eq!(
        state.worktrees[0].repos[0].base,
        git(&main, &["rev-parse", "HEAD"]).trim()
    );

    // The same key again: the same agent, and no second worktree.
    let again = tools
        .call(&me, spawn_in(Some("new"), "query audit"))
        .await
        .unwrap();
    assert!(
        matches!(again, ToolResponse::Spawned { existing: true, worktree: Some(n), .. } if n == name)
    );
    assert_eq!(handle.state().worktrees.len(), 1);

    // By default an agent works with its parent, wherever that is.
    let below = tools
        .call(&as_agent(&helper), spawn_in(None, "b"))
        .await
        .unwrap();
    assert!(matches!(&below, ToolResponse::Spawned { worktree: Some(n), .. } if *n == name));
    let (below_request, _) = next_permission(&mut rx, &id).await;

    // Named worktrees: one per name, shared by the agents sent there.
    let made = tools.call(&me, create("api")).await.unwrap();
    let ToolResponse::Worktree {
        existing: false,
        repos,
        ..
    } = &made
    else {
        panic!("unexpected {made:?}");
    };
    assert!(repos["app"].join("base.txt").is_file());
    let again = tools.call(&me, create("api")).await.unwrap();
    assert!(matches!(
        again,
        ToolResponse::Worktree { existing: true, .. }
    ));
    tools.call(&me, spawn_in(Some("api"), "c")).await.unwrap();
    let (named_request, _) = next_permission(&mut rx, &id).await;
    assert_eq!(f.router.sessions_of("helper")[2].spec.workdir, repos["app"]);
    assert_eq!(
        code(tools.call(&me, spawn_in(Some("nowhere"), "d")).await),
        ToolErrorCode::NotFound
    );
    for bad in ["../x", "run-1", "Api"] {
        assert_eq!(
            code(tools.call(&me, create(bad)).await),
            ToolErrorCode::InvalidInput
        );
    }
    // A branch somebody else made is not taken over.
    let taken = branch.replace("query-audit", "taken");
    git(&f.repo, &["branch", &taken]);
    assert_eq!(
        code(tools.call(&me, create("taken")).await),
        ToolErrorCode::Refused
    );

    // The same path in two worktrees is two files.
    let claim = |agent: &AgentId| {
        let (tools, caller) = (f.engine.tools(), as_agent(agent));
        async move {
            let path = "src/a.rs".into();
            tools.call(&caller, ToolRequest::ClaimFile { path }).await
        }
    };
    claim(&dev).await.unwrap();
    assert_eq!(
        claim(&helper).await.unwrap(),
        ToolResponse::Claimed {
            also_claimed_by: Vec::new()
        }
    );

    for request in [below_request, helper_request, named_request, dev_request] {
        f.engine
            .answer_permission(&id, &request, PermissionDecision::AllowOnce)
            .unwrap();
    }
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    assert_eq!(f.replay(&id), state);
    let names: Vec<_> = state.worktrees.iter().map(|w| w.name.clone()).collect();
    assert_eq!(names, ["query-audit", "api"]);

    // Closing the task: what is merged into the branch of the run goes, new work stays.
    commit(&copy, "audit.txt");
    commit(&repos["app"], "api.txt");
    git(&main, &["merge", "-q", &branch]);
    let target = ReleaseTarget {
        execution: id.clone(),
        folder: folder.clone(),
        mode: honeypot_engine::WorkspaceMode::Worktree,
        worktrees: names,
        repos: vec![ReleaseRepo {
            name: "app".into(),
            source: f.repo.clone(),
        }],
    };
    let risk = honeypot_engine::release::work_at_risk(&target);
    assert!(risk.iter().all(|r| r.kind == RiskKind::UnmergedCommits));
    assert!(risk.iter().any(|r| r.target.ends_with("/api")));
    let report = honeypot_engine::release::release_execution(&target);
    let kept: Vec<_> = report
        .iter()
        .filter(|r| r.outcome != ReleaseOutcome::Freed)
        .map(|r| r.target.rsplit('/').next().unwrap().to_owned())
        .collect();
    assert_eq!(kept.len(), 2, "{report:?}");
    assert!(kept.contains(&"api".to_owned()), "{kept:?}");
    assert!(!folder.worktrees().exists());

    honeypot_engine::release::purge_execution(&target);
    let left = git(&f.repo, &["branch", "--list", "hp/*"]);
    assert_eq!(left.trim(), taken);
}

/// Waits until `agent` is over.
async fn ended(f: &Fixture, id: &ExecutionId, agent: &AgentId) {
    for _ in 0..6000 {
        let agents = f.engine.agents(id);
        if !agents.iter().any(|a| a.id == *agent && a.status.is_live()) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("{agent} is still at work");
}

fn integrate(name: &str) -> ToolRequest {
    ToolRequest::IntegrateWorktree {
        name: name.into(),
        ask_human: false,
    }
}

fn merged(response: ToolResponse) -> (bool, RepoMerge) {
    let ToolResponse::Integrated {
        integrated,
        mut repos,
        ..
    } = response
    else {
        panic!("unexpected {response:?}");
    };
    (integrated, repos.remove("app").unwrap())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_worktree_is_merged_then_removed() {
    let f = Fixture::new(&[("dev", ""), ("helper", "")], &[("solo", SOLO)], None);
    f.router.script("dev", ASKS);
    f.router.script("helper", ASKS);
    let mut rx = f.engine.subscribe();
    let handle = f.start("solo", WorkspaceMode::Worktree);
    let id = handle.id().clone();
    let tools = f.engine.tools();
    let (dev_request, dev) = next_permission(&mut rx, &id).await;
    let me = Caller {
        execution: id.clone(),
        agent: dev,
    };
    let folder = f.folder_of(&id);
    let main = f.worktree(&id);
    let allow = |request: &RequestId| {
        f.engine
            .answer_permission(&id, request, PermissionDecision::AllowOnce)
            .unwrap();
    };

    let spawned = tools.call(&me, spawn_in(Some("new"), "a")).await.unwrap();
    let ToolResponse::Spawned {
        agent: helper,
        branch: Some(branch),
        warning: None,
        ..
    } = spawned
    else {
        panic!("unexpected {spawned:?}");
    };
    let (request, _) = next_permission(&mut rx, &id).await;
    let copy = folder.worktree("a").join("app");
    commit(&copy, "side.txt");
    // Somebody still works in it; and it is not merged from the inside.
    assert_eq!(
        code(tools.call(&me, integrate("a")).await),
        ToolErrorCode::Refused
    );
    let inside = Caller {
        execution: id.clone(),
        agent: helper.clone(),
    };
    assert_eq!(
        code(tools.call(&inside, integrate("a")).await),
        ToolErrorCode::Refused
    );
    allow(&request);
    ended(&f, &id, &helper).await;

    // Nothing that is not committed gets lost, on either side.
    for dir in [&copy, &main] {
        std::fs::write(dir.join("draft.txt"), "draft").unwrap();
        assert_eq!(
            code(tools.call(&me, integrate("a")).await),
            ToolErrorCode::Refused
        );
        std::fs::remove_file(dir.join("draft.txt")).unwrap();
    }

    // Both sides wrote the same file: nothing changes, the caller resolves it.
    std::fs::write(main.join("side.txt"), "mine\n").unwrap();
    git(&main, &["add", "-A"]);
    git(&main, &["commit", "-q", "-m", "mine"]);
    let (done, conflict) = merged(tools.call(&me, integrate("a")).await.unwrap());
    assert!(!done);
    assert_eq!(
        conflict,
        RepoMerge::Conflict {
            files: vec!["side.txt".into()]
        }
    );
    assert!(copy.is_dir());
    assert_eq!(git(&main, &["status", "--porcelain"]), "");
    git(&main, &["merge", "-q", "-X", "ours", "--no-edit", &branch]);
    let (done, repo) = merged(tools.call(&me, integrate("a")).await.unwrap());
    assert!(done);
    assert_eq!(repo, RepoMerge::UpToDate);
    assert!(!copy.exists());
    assert!(handle.state().worktrees[0].integrated);
    // The branch goes with the task; the name is not used twice.
    assert!(git(&f.repo, &["branch", "--list", &branch]).contains(&branch));
    for call in [integrate("a"), create("a"), spawn_in(Some("a"), "z")] {
        assert_eq!(code(tools.call(&me, call).await), ToolErrorCode::Refused);
    }

    // In the same files as another agent: allowed, with a warning.
    tools.call(&me, spawn_in(None, "b")).await.unwrap();
    let (first, _) = next_permission(&mut rx, &id).await;
    let spawned = tools.call(&me, spawn_in(None, "c")).await.unwrap();
    assert!(
        matches!(&spawned, ToolResponse::Spawned { warning: Some(w), .. } if w.contains("helper-3")),
        "{spawned:?}"
    );
    let (second, _) = next_permission(&mut rx, &id).await;

    // Commits left in a worktree: the agent is reminded of them before it finishes.
    tools.call(&me, create("late")).await.unwrap();
    commit(&folder.worktree("late").join("app"), "late.txt");
    for request in [first, second, dev_request] {
        allow(&request);
    }
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    assert_eq!(f.replay(&id), state);
    let prompts = &f.router.sessions_of("dev")[0].prompts;
    assert!(
        prompts.last().unwrap().contains("`late` holds 1 commit"),
        "{prompts:?}"
    );
}
