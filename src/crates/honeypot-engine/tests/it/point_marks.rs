//! The code of the points: what is kept when an agent starts one and when it finishes it.

use std::path::{Path, PathBuf};

use crate::common::*;
use honeypot_core::projection::{MarkedAt, PointSpan};
use honeypot_core::{
    ExecutionEvent, ExecutionId, ExecutionStatus, HumanAnswer, OpenChoice, OpenPoints,
    PermissionDecision, PointEdge, PointMark, RequestId, ReviewSeen,
};
use honeypot_engine::tools::{AgentId, ToolResponse};
use honeypot_engine::{Caller, EngineEvent, ReviewWords, ToolRequest, WorkspaceMode};
use honeypot_workspace::point_marks::code_between;
use tokio::sync::broadcast;

const FLOW: &str = r#"
name: flow
steps:
  - id: work
    type: agent
    agent: dev
  - id: review
    type: human_gate
    kind: review
"#;

/// Works until the permission is given.
const ASKS: &str = r#"
turns:
  - events:
      - { type: permission_requested, request_id: p1, tool: Bash, input: { command: "npm test" } }
      - { type: message, text: "Report." }
  - events: [{ type: message, text: "Report 2." }]
  - events: [{ type: message, text: "Report 3." }]
"#;

struct Lab {
    f: Fixture,
    rx: broadcast::Receiver<EngineEvent>,
    handle: honeypot_engine::ExecutionHandle,
    id: ExecutionId,
    asked: RequestId,
}

async fn asks(rx: &mut broadcast::Receiver<EngineEvent>, id: &ExecutionId) -> (RequestId, AgentId) {
    next_journal(rx, id, |e| match e {
        ExecutionEvent::PermissionRequested { request, agent, .. } => {
            Some((request.clone(), AgentId::from(agent.as_str())))
        }
        _ => None,
    })
    .await
}

async fn lab() -> Lab {
    let f = Fixture::new(&[("dev", ""), ("helper", "")], &[("flow", FLOW)], None);
    f.router.script("dev", ASKS);
    f.router.script("helper", ASKS);
    let mut rx = f.engine.subscribe();
    let handle = f.start("flow", WorkspaceMode::Worktree);
    let id = handle.id().clone();
    let (asked, _) = asks(&mut rx, &id).await;
    Lab {
        f,
        rx,
        handle,
        id,
        asked,
    }
}

impl Lab {
    /// Says it for an agent and waits for the snapshot.
    async fn mark(&mut self, agent: &str, point: u64, round: u32, edge: PointEdge) -> PointMark {
        self.f
            .engine
            .mark_point(&self.id, agent, point, round, edge);
        next_journal(&mut self.rx, &self.id, |e| match e {
            ExecutionEvent::PointMarked(mark) => Some(mark.clone()),
            _ => None,
        })
        .await
    }

    /// An agent of `dev-1` in a worktree of its own: its id, the name of the worktree, its folder.
    async fn helper_apart(&mut self) -> (AgentId, String, PathBuf) {
        let me = Caller {
            execution: self.id.clone(),
            agent: AgentId::from("dev-1"),
        };
        let spawned = self
            .f
            .engine
            .tools()
            .call(
                &me,
                ToolRequest::SpawnAgent {
                    agent: "helper".into(),
                    prompt: "help".into(),
                    repo: None,
                    key: Some("menu".into()),
                    label: None,
                    worktree: Some("new".into()),
                    items: Vec::new(),
                    optional: false,
                    early_result: false,
                    worker: false,
                    runs_on: Default::default(),
                },
            )
            .await
            .unwrap();
        let ToolResponse::Spawned {
            agent,
            worktree: Some(name),
            ..
        } = spawned
        else {
            panic!("unexpected {spawned:?}");
        };
        asks(&mut self.rx, &self.id.clone()).await;
        let copy = self.f.folder_of(&self.id).worktree(&name).join("app");
        (agent, name, copy)
    }

    fn span(&self, point: u64, round: u32) -> PointSpan {
        let state = self.f.replay(&self.id);
        state.point_marks.span(point, round).unwrap().clone()
    }

    /// The files of a round, or `None` when its code is gone.
    fn files(&self, dir: &Path, point: u64, round: u32) -> Option<Vec<String>> {
        let span = self.span(point, round);
        let at =
            |mark: Option<MarkedAt>| mark.and_then(|m| m.repos.first().map(|r| r.git_ref.clone()));
        let (from, to) = (at(span.start), at(span.end));
        let code = code_between(dir, "app", from.as_deref(), to.as_deref()).unwrap();
        (!code.gone).then(|| code.files.into_iter().map(|f| f.path).collect())
    }

    fn allow(&self) {
        self.f
            .engine
            .answer_permission(&self.id, &self.asked, PermissionDecision::AllowOnce)
            .unwrap();
    }
}

fn write(dir: &Path, name: &str) {
    std::fs::write(dir.join(name), format!("{name}\n")).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_point_keeps_what_changed_between_its_start_and_its_end() {
    let mut lab = lab().await;
    let dir = lab.f.worktree(&lab.id);
    write(&dir, "staged.txt");
    git(&dir, &["add", "staged.txt"]);

    lab.mark("dev-1", 4, 1, PointEdge::Start).await;
    write(&dir, "four.txt");
    let end = lab.mark("dev-1", 4, 1, PointEdge::End).await;
    assert!(end.mixed_with.is_empty() && end.from.is_empty());

    // Two points at once: the code of both is that of both.
    lab.mark("dev-1", 5, 1, PointEdge::Start).await;
    write(&dir, "five.txt");
    lab.mark("dev-1", 6, 1, PointEdge::Start).await;
    write(&dir, "six.txt");
    let five = lab.mark("dev-1", 5, 1, PointEdge::End).await;
    let six = lab.mark("dev-1", 6, 1, PointEdge::End).await;
    assert_eq!((five.mixed_with, six.mixed_with), (vec![6], vec![5]));

    // Nobody said that they started it: from the last snapshot.
    write(&dir, "seven.txt");
    let seven = lab.mark("dev-1", 7, 1, PointEdge::End).await;
    assert_eq!(seven.from.len(), 1);
    assert!(seven.mixed_with.is_empty());

    assert_eq!(lab.files(&dir, 4, 1).unwrap(), ["four.txt"]);
    assert_eq!(lab.files(&dir, 5, 1).unwrap(), ["five.txt", "six.txt"]);
    assert_eq!(lab.files(&dir, 6, 1).unwrap(), ["six.txt"]);
    assert_eq!(lab.files(&dir, 7, 1).unwrap(), ["seven.txt"]);
    // The index of the person holds what it held.
    let staged = git(&dir, &["diff", "--cached", "--name-only"]);
    assert_eq!(staged.trim(), "staged.txt");

    // The refs taken away: gone, and not the diff of something else.
    for mark in git(&dir, &["for-each-ref", "--format=%(refname)"]).lines() {
        if mark.contains("__hp-point-4-1-start") {
            git(&dir, &["update-ref", "-d", mark]);
        }
    }
    assert!(lab.files(&dir, 4, 1).is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_code_of_a_point_is_kept_for_three_rounds() {
    let mut lab = lab().await;
    let dir = lab.f.worktree(&lab.id);
    for round in 1..=4 {
        lab.mark("dev-1", 4, round, PointEdge::Start).await;
        write(&dir, &format!("round{round}.txt"));
        lab.mark("dev-1", 4, round, PointEdge::End).await;
    }
    // Another point, whose number starts the same way.
    lab.mark("dev-1", 41, 1, PointEdge::End).await;
    assert!(lab.files(&dir, 4, 1).is_none());
    assert_eq!(lab.files(&dir, 4, 2).unwrap(), ["round2.txt"]);
    assert_eq!(lab.files(&dir, 4, 4).unwrap(), ["round4.txt"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_point_done_in_another_worktree_shows_the_code_of_that_worktree() {
    let mut lab = lab().await;
    let main = lab.f.worktree(&lab.id);
    let (agent, name, copy) = lab.helper_apart().await;

    // One point in each folder at the same time: they are not mixed. The second one was never
    // started: it goes from the commit the worktree was made from.
    lab.mark("dev-1", 4, 1, PointEdge::Start).await;
    write(&main, "main.txt");
    write(&copy, "copy.txt");
    let five = lab.mark(agent.as_str(), 5, 1, PointEdge::End).await;
    let four = lab.mark("dev-1", 4, 1, PointEdge::End).await;
    assert_eq!(five.worktree.as_deref(), Some(name.as_str()));
    assert!(five.mixed_with.is_empty() && four.mixed_with.is_empty());
    assert_eq!(lab.files(&copy, 5, 1).unwrap(), ["copy.txt"]);
    assert_eq!(lab.files(&main, 4, 1).unwrap(), ["main.txt"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_point_handed_to_another_worktree_shows_no_code_rather_than_a_wrong_one() {
    let mut lab = lab().await;
    let main = lab.f.worktree(&lab.id);
    let (agent, name, copy) = lab.helper_apart().await;

    // Started here, then given to an agent that works there.
    lab.mark("dev-1", 4, 1, PointEdge::Start).await;
    let there = lab.mark(agent.as_str(), 4, 1, PointEdge::Start).await;
    assert_eq!(there.worktree.as_deref(), Some(name.as_str()));
    write(&main, "of-something-else.txt");
    write(&copy, "copy.txt");
    lab.mark(agent.as_str(), 4, 1, PointEdge::End).await;
    assert_eq!(lab.files(&main, 4, 1), None);
    // Whoever says it.
    lab.mark("dev-1", 4, 1, PointEdge::End).await;
    assert_eq!(lab.files(&main, 4, 1), None);

    // The start there was never said.
    lab.mark("dev-1", 5, 1, PointEdge::Start).await;
    lab.mark(agent.as_str(), 5, 1, PointEdge::End).await;
    assert_eq!(lab.files(&main, 5, 1), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_gate_waits_for_the_snapshots_and_keeps_what_was_before_the_eyes() {
    let mut lab = lab().await;
    let dir = lab.f.worktree(&lab.id);
    write(&dir, "four.txt");
    lab.f
        .engine
        .mark_point(&lab.id, "dev-1", 4, 1, PointEdge::End);
    lab.allow();
    let (request, _, _) = next_human(&mut lab.rx, &lab.id).await;

    // Asked before the gate: in the journal before the gate.
    let journal = lab.f.journal(&lab.id);
    let at = |wanted: fn(&ExecutionEvent) -> bool| journal.iter().position(|e| wanted(&e.event));
    let marked = at(|e| matches!(e, ExecutionEvent::PointMarked(_))).unwrap();
    let opened = at(|e| matches!(e, ExecutionEvent::GateOpened(_))).unwrap();
    assert!(marked < opened);

    let seen = lab.f.engine.gate_edits(&lab.id).unwrap().unwrap();
    let open = OpenPoints {
        choice: OpenChoice::Accept,
        points: vec![6],
    };
    let words = ReviewWords {
        seen: Some(seen.edits.revision.clone()),
        documents: [("plan".to_owned(), 2)].into(),
        points: vec![4],
        open: Some(open.clone()),
        ..ReviewWords::default()
    };
    let approve = HumanAnswer::Approve { comment: None };
    lab.f
        .engine
        .answer_gate(&lab.id, &request, approve, words)
        .unwrap();
    let id = lab.id.clone();
    assert_finished(&finish(lab.handle).await, ExecutionStatus::Succeeded);
    let last = lab.f.replay(&id).gates.last_review.unwrap();
    assert_eq!(
        last.saw,
        ReviewSeen {
            code: Some(seen.edits.revision),
            documents: [("plan".to_owned(), 2)].into(),
            points: vec![4],
            open: Some(open),
        }
    );

    // The run is over: nothing is written in its journal any more.
    let lines = lab.f.journal(&id).len();
    lab.f.engine.mark_point(&id, "dev-1", 4, 2, PointEdge::End);
    assert_eq!(lab.f.journal(&id).len(), lines);
}
