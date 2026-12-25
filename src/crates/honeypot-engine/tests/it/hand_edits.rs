//! The human changes the code themselves while the run waits at a gate.

use std::path::Path;

use crate::common::*;
use honeypot_core::answered::DeviceRef;
use honeypot_core::{
    ExecutionEvent, ExecutionId, ExecutionStatus, FileChange, HandEdits, HumanAnswer, NoteLines,
    NoteSide, RequestId, ReviewNote,
};
use honeypot_engine::{EngineError, GateEdits, ReviewWords, TaskSpec, WorkspaceMode};

use crate::engine::{DEV_SUMMARY, approve};

/// `implement` writes a file, `review` waits, `finish` goes on from there.
fn flow(rollback: bool) -> String {
    format!(
        r#"
name: flow
steps:
  - id: implement
    type: agent
    agent: dev
    output: summary.md
  - id: edit
    type: action
    action: run_command
    command: echo changed>> touched.txt
  - id: review
    type: human_gate
    kind: review
    show: summary.md
    on_reject: {{ goto: implement }}
    rollback: {rollback}
  - id: finish
    type: agent
    agent: closer
"#
    )
}

fn fixture(rollback: bool) -> Fixture {
    let f = Fixture::new(
        &[("dev", ""), ("closer", "")],
        &[("flow", &flow(rollback))],
        None,
    );
    f.router.script("dev", DEV_SUMMARY);
    f.router.script(
        "closer",
        "turns: [{ events: [{ type: message, text: Done. }] }]",
    );
    f
}

fn write(dir: &Path, name: &str, text: &str) {
    std::fs::write(dir.join(name), text).unwrap();
}

fn read(dir: &Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(name))
        .unwrap()
        .replace("\r\n", "\n")
}

fn reject() -> HumanAnswer {
    HumanAnswer::Reject {
        feedback: "Please add tests".into(),
    }
}

fn edits(f: &Fixture, id: &ExecutionId) -> GateEdits {
    f.engine.gate_edits(id).unwrap().expect("a gate waits")
}

/// Answers with what is on the disk now before the eyes.
fn answer(f: &Fixture, id: &ExecutionId, request: &RequestId, answer: HumanAnswer) {
    let words = ReviewWords {
        seen: Some(edits(f, id).edits.revision),
        ..ReviewWords::default()
    };
    f.engine.answer_gate(id, request, answer, words).unwrap();
}

fn noted(f: &Fixture, id: &ExecutionId) -> Vec<HandEdits> {
    let records = f.replay(id).gates.hand_edits;
    records.into_iter().map(|record| record.edits).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_approval_waits_until_the_hand_edits_were_seen_and_the_next_agent_is_told() {
    let f = fixture(false);
    let mut rx = f.engine.subscribe();
    let handle = f.start("flow", WorkspaceMode::Worktree);
    let id = handle.id().clone();
    let (request, _, _) = next_human(&mut rx, &id).await;
    assert!(edits(&f, &id).edits.repos.is_empty(), "nothing yet");

    let dir = f.worktree(&id);
    write(&dir, "touched.txt", "by hand\n");
    write(&dir, "new file.md", "one\ntwo\n");
    git(&dir, &["mv", "README.md", "GUIDE.md"]);

    // Nobody saw them: refused, and still waiting.
    let refused = f.engine.answer_human(&id, &request, approve());
    assert!(
        matches!(refused, Err(EngineError::HandEdits)),
        "{refused:?}"
    );

    let seen = edits(&f, &id);
    assert!(!seen.shared);
    let files: Vec<(&str, FileChange)> = seen.edits.repos[0]
        .files
        .iter()
        .map(|file| (file.path.as_str(), file.change))
        .collect();
    assert_eq!(
        files,
        [
            ("GUIDE.md", FileChange::Renamed),
            ("new file.md", FileChange::Added),
            ("touched.txt", FileChange::Modified),
        ]
    );
    assert_eq!(
        seen.edits.repos[0].files[0].from.as_deref(),
        Some("README.md")
    );

    // They go on typing in their editor: what they saw is no longer what there is.
    write(&dir, "touched.txt", "by hand, again\n");
    let words = ReviewWords {
        seen: Some(seen.edits.revision),
        ..ReviewWords::default()
    };
    let refused = f.engine.answer_gate(&id, &request, approve(), words);
    assert!(
        matches!(refused, Err(EngineError::CodeChanged)),
        "{refused:?}"
    );

    answer(&f, &id, &request, approve());
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    assert_eq!(state.gates.hand_edits.len(), 1);
    let told = &f.router.sessions_of("closer")[0].prompts[0];
    assert!(told.contains("## Files changed by hand"), "{told}");
    assert!(told.contains("`touched.txt` (edited)"), "{told}");
    assert!(told.contains("`new file.md` (new)"), "{told}");
    assert!(
        told.contains("`GUIDE.md` (renamed from `README.md`)"),
        "{told}"
    );
    // Left as they are: not committed, not lost.
    assert_eq!(read(&dir, "touched.txt"), "by hand, again\n");
    assert!(git(&dir, &["status", "--short"]).contains("new file.md"));
    assert_eq!(f.replay(&id), state);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_approval_without_hand_edits_needs_nothing_more() {
    let f = fixture(false);
    let mut rx = f.engine.subscribe();
    let handle = f.start("flow", WorkspaceMode::Worktree);
    let id = handle.id().clone();
    let (request, _, _) = next_human(&mut rx, &id).await;
    f.engine.answer_human(&id, &request, approve()).unwrap();
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
    assert!(noted(&f, &id).is_empty());
    let told = &f.router.sessions_of("closer")[0].prompts[0];
    assert!(!told.contains("changed by hand"), "{told}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_correction_keeps_the_hand_edits_and_the_review_is_remembered() {
    let f = fixture(false);
    let mut rx = f.engine.subscribe();
    let handle = f.start("flow", WorkspaceMode::Worktree);
    let id = handle.id().clone();
    let (request, _, _) = next_human(&mut rx, &id).await;
    let dir = f.worktree(&id);
    // A commit made by hand, and a deleted file.
    write(&dir, "mine.txt", "mine\n");
    git(&dir, &["add", "mine.txt"]);
    git(&dir, &["commit", "-q", "-m", "My own fix"]);
    std::fs::remove_file(dir.join("README.md")).unwrap();

    let comment = ReviewNote {
        path: "touched.txt".into(),
        lines: Some(NoteLines {
            side: NoteSide::New,
            start: 1,
            end: 3,
        }),
        code: "changed".into(),
        text: "Why?".into(),
    };
    let words = ReviewWords {
        seen: Some(edits(&f, &id).edits.revision),
        message: Some("Please add tests".into()),
        comments: vec![comment.clone()],
        ..ReviewWords::default()
    };
    f.engine
        .answer_gate(&id, &request, reject(), words)
        .unwrap();

    let (request, _, _) = next_human(&mut rx, &id).await;
    let told = &f.router.sessions_of("dev")[1].prompts[0];
    assert!(told.contains("`README.md` (deleted)"), "{told}");
    assert!(told.contains("\"My own fix\""), "{told}");
    assert_eq!(read(&dir, "mine.txt"), "mine\n");

    let state = f.replay(&id);
    let review = state.gates.last_review.clone().expect("a last review");
    assert_eq!(review.comments, [comment]);
    assert_eq!(review.message.as_deref(), Some("Please add tests"));
    // The code they had before them, with their own edits, is the base of the next look.
    let mark = &review.repos[0].git_ref;
    let since = git(&dir, &["diff", "--name-only", mark]);
    assert_eq!(since.trim(), "touched.txt");
    // The gate starts again from the code of now: the former edits are not new ones.
    assert!(edits(&f, &id).edits.repos.is_empty());
    f.engine.answer_human(&id, &request, approve()).unwrap();
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rollback_puts_the_hand_edits_aside_and_says_where() {
    let f = fixture(true);
    let mut rx = f.engine.subscribe();
    let handle = f.start("flow", WorkspaceMode::Worktree);
    let id = handle.id().clone();
    let (request, _, _) = next_human(&mut rx, &id).await;
    let dir = f.worktree(&id);
    write(&dir, "mine.txt", "mine\n");
    answer(&f, &id, &request, reject());

    let (request, _, _) = next_human(&mut rx, &id).await;
    assert!(!dir.join("mine.txt").exists());
    let record = f.replay(&id).gates.hand_edits.remove(0);
    let safety = record.put_aside.get("app").expect("a safety copy").clone();
    assert_eq!(
        git(&dir, &["show", &format!("{safety}:mine.txt")]).trim(),
        "mine"
    );
    let told = &f.router.sessions_of("dev")[1].prompts[0];
    assert!(told.contains("put aside since"), "{told}");
    assert!(told.contains(&safety), "{told}");
    assert!(!told.contains("## Files changed by hand"), "{told}");
    f.engine.answer_human(&id, &request, approve()).unwrap();
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_repository_is_watched_and_the_current_branch_is_said_to_be_shared() {
    let f = fixture(false);
    let web = f.tmp.path().join("web");
    init_repo(&web);
    let slashes = |path: &Path| path.display().to_string().replace('\\', "/");
    std::fs::write(
        f.config_root
            .join("projects")
            .join(PROJECT)
            .join("project.yaml"),
        format!(
            "name: Demo\nrepos:\n  - name: app\n    path: '{}'\n  - name: web\n    path: '{}'\n",
            slashes(&f.repo),
            slashes(&web)
        ),
    )
    .unwrap();
    let mut rx = f.engine.subscribe();
    let handle = f.start("flow", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let (request, _, _) = next_human(&mut rx, &id).await;
    write(&f.repo, "app.txt", "a\n");
    write(&web, "web.txt", "w\n");
    let seen = edits(&f, &id);
    assert!(seen.shared);
    let repos: Vec<&str> = seen.edits.repos.iter().map(|r| r.repo.as_str()).collect();
    assert_eq!(repos, ["app", "web"]);
    answer(&f, &id, &request, approve());
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
    assert!(noted(&f, &id)[0].shared);
    let told = &f.router.sessions_of("closer")[0].prompts[0];
    assert!(told.contains("may come from another program"), "{told}");
    assert!(told.contains("Repository web:"), "{told}");
    assert_eq!(read(&web, "web.txt"), "w\n");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_changed_while_the_service_was_stopped_is_seen() {
    let f = fixture(false);
    let mut rx = f.engine.subscribe();
    let handle = f.start("flow", WorkspaceMode::Worktree);
    let id = handle.id().clone();
    next_human(&mut rx, &id).await;
    let dir = f.worktree(&id);
    write(&dir, "before.txt", "b\n");
    f.engine.shut_down().await;
    drop(handle);
    write(&dir, "during.txt", "d\n");

    let mut harnesses = honeypot_engine::HarnessRegistry::new();
    harnesses.register_bridged(
        honeypot_core::HarnessKind::Fake,
        std::sync::Arc::new(f.router.clone()),
    );
    let engine = honeypot_engine::Engine::new(honeypot_engine::EngineConfig::new(
        f.layout.clone(),
        harnesses,
    ));
    let folder = f.folder_of(&id);
    engine.recover_interrupted(&folder).unwrap();
    let mut rx = engine.subscribe();
    let task = TaskSpec::new("Add a greeting");
    let handle = engine
        .resume_interrupted(&f.project(), &id, &folder, task)
        .unwrap();
    let (request, _, _) = next_human(&mut rx, &id).await;
    let seen = engine.gate_edits(&id).unwrap().expect("a gate waits");
    let files: Vec<&str> = seen.edits.repos[0]
        .files
        .iter()
        .map(|file| file.path.as_str())
        .collect();
    assert_eq!(files, ["before.txt", "during.txt"]);
    let words = ReviewWords {
        seen: Some(seen.edits.revision),
        ..ReviewWords::default()
    };
    engine.answer_gate(&id, &request, approve(), words).unwrap();
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_that_answers_the_human_is_not_taken_for_them() {
    let f = fixture(false);
    // The talk goes on until the run ends: the agent is at work when the gate is answered.
    let talk = "resumed: [{ events: [{ type: message, text: Again. }], hang: true }]";
    f.router.script("dev", &format!("{DEV_SUMMARY}{talk}"));
    let mut rx = f.engine.subscribe();
    let handle = f.start("flow", WorkspaceMode::Worktree);
    let id = handle.id().clone();
    let (request, _, _) = next_human(&mut rx, &id).await;
    let dir = f.worktree(&id);
    write(&dir, "mine.txt", "mine\n");
    f.engine
        .continue_agent(
            &f.project(),
            &id,
            &f.folder_of(&id),
            TaskSpec::new("Add a greeting"),
            "dev-1",
            "Rename it.".into(),
            false,
        )
        .await
        .unwrap();
    // Theirs is written down before the agent works; what comes now is not.
    assert_eq!(noted(&f, &id)[0].repos[0].files[0].path, "mine.txt");
    assert!(f.engine.gate_edits(&id).unwrap().is_none());
    write(&dir, "agent.txt", "agent\n");
    // Nothing to compare with what a phone showed: it waits for the agent.
    let seen = Some("any".to_owned());
    let refused = from_phone(&f, &id, &request, approve(), seen);
    assert!(
        matches!(refused, Err(EngineError::CodeChanged)),
        "{refused:?}"
    );
    f.engine.answer_human(&id, &request, approve()).unwrap();
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
    assert_eq!(noted(&f, &id).len(), 1);
    let _ = f.engine.cancel(&id).await;
}

/// The same answer from a paired phone.
fn from_phone(
    f: &Fixture,
    id: &ExecutionId,
    request: &RequestId,
    answer: HumanAnswer,
    seen: Option<String>,
) -> Result<(), EngineError> {
    let words = ReviewWords {
        seen,
        ..ReviewWords::default()
    };
    let phone = DeviceRef {
        id: "d1".into(),
        name: "Pixel".into(),
    };
    f.engine
        .answer_gate_from(id, request, answer, words, Some(phone))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_phone_answers_only_for_the_code_it_showed_even_among_other_runs() {
    let f = fixture(false);
    let mut rx = f.engine.subscribe();
    let handle = f.start("flow", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let (request, _, _) = next_human(&mut rx, &id).await;
    // Another run works in the same folder: the PC is not held back by what it writes.
    let other = f.start("flow", WorkspaceMode::CurrentBranch);
    let of_other = other.id().clone();
    let (last, _, _) = next_human(&mut rx, &of_other).await;
    assert!(edits(&f, &id).crowded);

    let old = edits(&f, &id).edits.revision;
    write(&f.repo, "late.txt", "one\n");
    let changed = |refused| matches!(refused, Err(EngineError::CodeChanged));
    let answer = |answer, seen| from_phone(&f, &id, &request, answer, seen);
    assert!(changed(answer(approve(), Some(old.clone()))));
    assert!(changed(answer(reject(), Some(old.clone()))));
    assert!(matches!(
        answer(approve(), None),
        Err(EngineError::HandEdits)
    ));
    // As before on the PC.
    let words = ReviewWords {
        seen: Some(old),
        ..ReviewWords::default()
    };
    f.engine
        .answer_gate(&of_other, &last, approve(), words)
        .unwrap();
    assert_finished(&finish(other).await, ExecutionStatus::Succeeded);
    answer(approve(), Some(edits(&f, &id).edits.revision)).unwrap();
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
}

/// An agent goes back to work while the answer of a phone is being taken in. Git is made slow, so
/// that it always happens between the look at the code and the answer in the journal.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn no_answer_is_taken_in_once_an_agent_works_again() {
    let f = fixture(false);
    let talk = "resumed: [{ events: [{ type: message, text: Again. }], hang: true }]";
    f.router.script("dev", &format!("{DEV_SUMMARY}{talk}"));
    let mut rx = f.engine.subscribe();
    let handle = f.start("flow", WorkspaceMode::Worktree);
    let id = handle.id().clone();
    let (request, _, _) = next_human(&mut rx, &id).await;
    let dir = f.worktree(&id);
    let slow = "f() { sleep 1; cat; }; f";
    git(&dir, &["config", "filter.slow.clean", slow]);
    write(&dir, ".gitattributes", "slow.txt filter=slow\n");
    write(&dir, "slow.txt", "mine\n");
    let seen = Some(edits(&f, &id).edits.revision);

    let folder = f.folder_of(&id);
    let project = f.project();
    let answered = std::thread::scope(|scope| {
        let answered = scope.spawn(|| from_phone(&f, &id, &request, approve(), seen));
        std::thread::sleep(std::time::Duration::from_millis(400));
        let sent = f.engine.continue_agent(
            &project,
            &id,
            &folder,
            TaskSpec::new("Add a greeting"),
            "dev-1",
            "Rename it.".into(),
            false,
        );
        tokio::task::block_in_place(|| tokio::runtime::Handle::current().block_on(sent)).unwrap();
        answered.join().unwrap()
    });

    // Either the answer came first, or it was refused.
    let events = f.journal(&id);
    let at = |of: fn(&ExecutionEvent) -> bool| events.iter().position(|e| of(&e.event));
    let written = at(|event| matches!(event, ExecutionEvent::HumanMessage { .. }));
    let taken_in = at(|event| matches!(event, ExecutionEvent::HumanAnswered { .. }));
    assert_eq!(answered.is_ok(), taken_in.is_some(), "{answered:?}");
    if taken_in.is_some() {
        assert!(taken_in < written, "{taken_in:?} {written:?}");
    }
    if answered.is_err() {
        f.engine.answer_human(&id, &request, approve()).unwrap();
    }
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
    let _ = f.engine.cancel(&id).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_phone_that_does_not_say_what_it_showed_approves_nothing() {
    let f = fixture(false);
    let mut rx = f.engine.subscribe();
    let handle = f.start("flow", WorkspaceMode::Worktree);
    let id = handle.id().clone();
    let (request, _, _) = next_human(&mut rx, &id).await;
    let refused = from_phone(&f, &id, &request, approve(), None);
    assert!(
        matches!(refused, Err(EngineError::CodeChanged)),
        "{refused:?}"
    );
    let seen = edits(&f, &id).edits.revision;
    from_phone(&f, &id, &request, approve(), Some(seen)).unwrap();
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_can_be_stopped_whatever_changed() {
    let f = fixture(false);
    let mut rx = f.engine.subscribe();
    let handle = f.start("flow", WorkspaceMode::Worktree);
    let id = handle.id().clone();
    let (request, _, _) = next_human(&mut rx, &id).await;
    write(&f.worktree(&id), "mine.txt", "mine\n");
    f.engine
        .answer_human(&id, &request, HumanAnswer::Abort)
        .unwrap();
    assert_finished(&finish(handle).await, ExecutionStatus::Cancelled);
    assert_eq!(read(&f.worktree(&id), "mine.txt"), "mine\n");
}

/// Going back to the first step takes its checkpoint again: the changes of the first pass must
/// not leave the diff of the run.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn all_the_changes_still_hold_the_first_pass_after_a_correction() {
    let f = fixture(false);
    let mut rx = f.engine.subscribe();
    let handle = f.start("flow", WorkspaceMode::Worktree);
    let id = handle.id().clone();
    let (request, _, _) = next_human(&mut rx, &id).await;
    f.engine.answer_human(&id, &request, reject()).unwrap();
    let (request, _, _) = next_human(&mut rx, &id).await;
    let dir = f.worktree(&id);
    let start = honeypot_engine::marks::start_ref(&dir, id.as_str(), None)
        .unwrap()
        .expect("the code before the run is kept");
    let files = git(&dir, &["ls-tree", "--name-only", &start]);
    assert_eq!(files.trim(), "README.md");
    assert_eq!(read(&dir, "touched.txt").lines().count(), 2);
    f.engine.answer_human(&id, &request, approve()).unwrap();
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
}
