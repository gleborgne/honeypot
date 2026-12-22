//! Named worktrees: agents that write at the same time each get their own copy of the code.

#![allow(clippy::unwrap_used)]

mod common;

use std::path::Path;

use common::*;
use honeypot_core::{ExecutionEvent, ExecutionId, ExecutionStatus, PermissionDecision, RequestId};
use honeypot_engine::release::{ReleaseOutcome, ReleaseRepo, ReleaseTarget, RiskKind};
use honeypot_engine::tools::{AgentId, ToolError, ToolErrorCode, ToolResponse};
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
