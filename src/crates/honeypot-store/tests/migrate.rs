//! Conversion of a data folder from one journal per project to one folder per task.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use honeypot_core::{
    GlobalEvent, GlobalState, ProjectEvent, ProjectState, Projection, TaskBoard, TaskEvent, TaskId,
    TaskState,
};
use honeypot_store::{
    DataLayout, EventLog, MigrationReport, StoreError, migrate_to_task_folders, read_from,
};
use serde_json::{Value, json};

const DONE: MigrationReport = MigrationReport {
    projects: 2,
    tasks: 3,
    runs: 2,
};
const NOTHING: MigrationReport = MigrationReport {
    projects: 0,
    tasks: 0,
    runs: 0,
};

fn write(path: &Path, content: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

/// A journal of version 1; the minute of each timestamp is the line number.
fn old_journal(events: &[Value]) -> String {
    let line = |(i, event): (usize, &Value)| {
        let ts = format!("2026-12-01T10:{:02}:00Z", i + 1);
        format!(
            "{}\n",
            json!({"v": 1, "seq": i + 1, "ts": ts, "event": event})
        )
    };
    events.iter().enumerate().map(line).collect()
}

fn created(task: &str, title: &str) -> Value {
    json!({"type": "task_created", "task": task, "title": title, "description": "d"})
}

fn run(task: &str, execution: &str) -> Value {
    json!({"type": "execution_created", "task": task, "execution": execution, "orchestration": "default"})
}

fn proposed(proposal: &str, execution: &str) -> Value {
    json!({"type": "task_proposed", "proposal": proposal, "execution": execution,
           "title": "More", "proposed_by": "dev", "step": "spec"})
}

fn api_events() -> Vec<Value> {
    vec![
        created("t1", "Login"),
        created("t2", "Logout"),
        created("gone", "Deleted"),
        run("t1", "e1"),
        run("gone", "e-gone"),
        proposed("p1", "e1"),
        proposed("p2", "e1"),
        json!({"type": "task_proposal_resolved", "proposal": "p1", "accepted_as": "t2"}),
        json!({"type": "stall_alert_dismissed", "execution": "e1", "alert": "a1"}),
        json!({"type": "stall_alert_dismissed", "execution": "unknown", "alert": "a2"}),
        json!({"type": "launch_scheduled", "task": "t2", "at": "2027-01-01T08:00:00Z",
               "orchestration": "default", "mode": "worktree"}),
        json!({"type": "task_dependency_added", "task": "t2", "depends_on": "t1"}),
        json!({"type": "chat_created", "chat": "c1", "harness": "claude", "model": null}),
        json!({"type": "todo_reordered", "order": ["t1", "t2"]}),
        json!({"type": "todo_reordered", "order": ["t2", "gone", "t1"]}),
        json!({"type": "task_deleted", "task": "gone"}),
    ]
}

fn web_events() -> Vec<Value> {
    vec![
        json!({"type": "chat_created", "chat": "c2", "harness": "codex", "model": null}),
        created("t3", "Home page"),
        run("t3", "e3"),
        json!({"type": "todo_reordered", "order": ["t3"]}),
    ]
}

/// Two projects as the previous version left them.
fn fixture() -> (tempfile::TempDir, DataLayout) {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let api = data.join("projects/api");
    let web = data.join("projects/web");
    write(&api.join("events.jsonl"), &old_journal(&api_events()));
    write(&web.join("events.jsonl"), &old_journal(&web_events()));
    write(&api.join("snapshots/1.json"), "{}");
    write(&api.join("executions/e1/events.jsonl"), "run one\n");
    write(&api.join("executions/e1/artifacts/spec.md"), "# Spec");
    write(&api.join("executions/e1/attachments/a.png"), "a");
    write(&api.join("executions/e1/snapshots/1.json"), "{}");
    write(&api.join("executions/e-gone/events.jsonl"), "");
    write(&api.join("executions/orphan/events.jsonl"), "");
    write(&web.join("executions/e3/events.jsonl"), "run three\n");
    write(&api.join("tasks/t1/attachments/shot.png"), "png");
    write(&api.join("tasks/gone/attachments/shot.png"), "png");
    let layout = DataLayout::new(data);
    (dir, layout)
}

/// Every file and folder below `root`; a folder has no content.
fn tree(root: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut out = BTreeMap::new();
    let mut todo = vec![root.to_path_buf()];
    while let Some(dir) = todo.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let content = path.is_file().then(|| fs::read(&path).unwrap());
            if content.is_none() {
                todo.push(path.clone());
            }
            out.insert(path.strip_prefix(root).unwrap().to_path_buf(), content);
        }
    }
    out
}

/// The tree without the global journal, whose timestamp is the time of the conversion.
fn converted(layout: &DataLayout) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut tree = tree(layout.root());
    tree.remove(Path::new("global/events.jsonl"));
    tree
}

fn todo_orders(layout: &DataLayout) -> Vec<Vec<TaskId>> {
    read_from::<GlobalEvent>(layout.global_events(), 1)
        .unwrap()
        .into_iter()
        .filter_map(|e| match e.event {
            GlobalEvent::TodoReordered { order } => Some(order),
            _ => None,
        })
        .collect()
}

fn ids(ids: &[&str]) -> Vec<TaskId> {
    ids.iter().map(|id| TaskId::from(*id)).collect()
}

fn board(layout: &DataLayout) -> TaskBoard {
    let states = layout.task_folders().unwrap().into_iter().map(|folder| {
        let (log, events) = EventLog::<TaskEvent>::open(folder.events()).unwrap();
        assert_eq!(log.next_seq(), events.len() as u64 + 1);
        TaskState::replay(&events)
    });
    let global = GlobalState::replay(&read_from(layout.global_events(), 1).unwrap());
    TaskBoard::new(states, &global.todo_order, &global.tree)
}

#[test]
fn converts_a_data_folder_and_keeps_the_old_files() {
    let (_dir, layout) = fixture();
    let before = tree(layout.root());
    assert_eq!(migrate_to_task_folders(&layout).unwrap(), DONE);

    let board = board(&layout);
    assert_eq!(
        board.tasks.keys().cloned().collect::<Vec<_>>(),
        ids(&["t1", "t2", "t3"])
    );
    let (t1, t2) = (&board.tasks[&"t1".into()], &board.tasks[&"t2".into()]);
    assert_eq!(t1.projects, ["api".into()]);
    assert_eq!(board.tasks[&"t3".into()].projects, ["web".into()]);
    assert_eq!(t1.human_executions().next_back(), Some(&"e1".into()));
    assert_eq!(t1.created_at.to_string(), "2026-12-01T10:01:00Z");
    assert!(t2.depends_on.contains(&"t1".into()));
    assert!(board.scheduled.contains_key(&"t2".into()));
    assert_eq!(board.proposals.keys().collect::<Vec<_>>(), ["p2"]);
    assert!(board.alert_dismissed(&"e1".into(), "a1"));
    assert_eq!(board.todo_order, ids(&["t2", "t1", "t3"]));
    assert_eq!(todo_orders(&layout), [ids(&["t2", "t1", "t3"])]);

    for (project, chat) in [("api", "c1"), ("web", "c2")] {
        let path = layout.project_events(&project.into());
        let (log, events) = EventLog::<ProjectEvent>::open(path).unwrap();
        assert_eq!((events.len(), log.next_seq()), (1, 2));
        let state = ProjectState::replay(&events);
        assert!(state.chats.contains_key(&chat.into()));
    }

    let t1 = layout.new_task(&"t1".into(), "Login");
    let events = read_from::<TaskEvent>(t1.events(), 1).unwrap();
    assert!(events.iter().any(|e| matches!(
        &e.event,
        TaskEvent::ExecutionCreated { project, .. } if project.as_str() == "api"
    )));
    let e1 = t1.run_dir(&"e1".into());
    let read = |file: &str| fs::read_to_string(e1.join(file)).unwrap();
    assert_eq!(read("events.jsonl"), "run one\n");
    assert_eq!(read("artifacts/spec.md"), "# Spec");
    assert!(e1.join("attachments/a.png").is_file());
    assert!(!e1.join("snapshots").exists());
    assert!(t1.files().join("shot.png").is_file());
    assert_eq!(layout.task_folders().unwrap().len(), 3);
    assert!(!layout.root().join("tasks.partial").exists());

    // Nothing of the user's is lost: every old file is still there, journals renamed.
    let after = tree(layout.root());
    for (path, content) in before {
        if path.starts_with("projects/api/snapshots") {
            assert!(!after.contains_key(&path));
        } else if path.ends_with("events.jsonl") && path.components().count() == 3 {
            assert_eq!(after[&path.with_file_name("events.v1.jsonl")], content);
        } else {
            assert_eq!(after[&path], content, "{}", path.display());
        }
    }

    let done = tree(layout.root());
    assert_eq!(migrate_to_task_folders(&layout).unwrap(), NOTHING);
    assert_eq!(tree(layout.root()), done);
}

/// Puts a project back as it was before its journal was switched: `events.jsonl.new`
/// written, the old journal under its old name or already renamed.
fn unswitch(layout: &DataLayout, project: &str, old_renamed: bool) {
    let dir = layout.project_dir(&project.into());
    fs::rename(dir.join("events.jsonl"), dir.join("events.jsonl.new")).unwrap();
    if !old_renamed {
        fs::rename(dir.join("events.v1.jsonl"), dir.join("events.jsonl")).unwrap();
        if project == "api" {
            write(&dir.join("snapshots/1.json"), "{}");
        }
    }
}

#[test]
fn a_crash_before_the_commit_starts_again() {
    let (_dir, reference) = fixture();
    migrate_to_task_folders(&reference).unwrap();

    // While building the folders.
    let (_dir, layout) = fixture();
    write(
        &layout.root().join("tasks.partial/junk/events.jsonl"),
        "half",
    );
    let api = layout.project_dir(&"api".into());
    write(&api.join("events.jsonl.tmp"), "half");
    assert_eq!(migrate_to_task_folders(&layout).unwrap(), DONE);
    assert_eq!(converted(&layout), converted(&reference));

    // Just before renaming `tasks.partial`: everything else is written.
    let (_dir, layout) = fixture();
    migrate_to_task_folders(&layout).unwrap();
    fs::rename(layout.tasks_dir(), layout.root().join("tasks.partial")).unwrap();
    unswitch(&layout, "api", false);
    unswitch(&layout, "web", false);
    assert_eq!(migrate_to_task_folders(&layout).unwrap(), DONE);
    assert_eq!(converted(&layout), converted(&reference));
    assert_eq!(todo_orders(&layout).len(), 1);
}

#[test]
fn a_crash_after_the_commit_only_finishes_the_renames() {
    let (_dir, reference) = fixture();
    migrate_to_task_folders(&reference).unwrap();

    // Per project: still to switch, and if so whether the old journal is renamed.
    let states = [None, Some(false), Some(true)];
    for api in states {
        for web in states {
            let (_dir, layout) = fixture();
            migrate_to_task_folders(&layout).unwrap();
            for (project, state) in [("api", api), ("web", web)] {
                if let Some(old_renamed) = state {
                    unswitch(&layout, project, old_renamed);
                }
            }
            let report = MigrationReport {
                projects: usize::from(api.is_some()) + usize::from(web.is_some()),
                ..NOTHING
            };
            assert_eq!(migrate_to_task_folders(&layout).unwrap(), report);
            assert_eq!(converted(&layout), converted(&reference), "{api:?} {web:?}");
            assert_eq!(todo_orders(&layout).len(), 1);
        }
    }
}

#[test]
fn a_project_brought_back_later_leaves_the_task_folders_alone() {
    let (_dir, layout) = fixture();
    migrate_to_task_folders(&layout).unwrap();
    // The human went on working with one of the tasks.
    let t1 = layout.new_task(&"t1".into(), "Login");
    let (mut log, _) = EventLog::<TaskEvent>::open(t1.events()).unwrap();
    log.append(TaskEvent::TaskClosed).unwrap();
    drop(log);
    let kept = tree(t1.dir());

    let docs = layout.project_dir(&"docs".into());
    let events = [
        created("t4", "Readme"),
        run("t4", "e4"),
        json!({"type": "todo_reordered", "order": ["t4"]}),
    ];
    write(&docs.join("events.jsonl"), &old_journal(&events));
    write(&docs.join("executions/e4/events.jsonl"), "run four\n");
    // And an old journal of a project converted before.
    let api = layout.project_dir(&"api".into());
    write(&api.join("events.jsonl"), &old_journal(&api_events()));

    let report = MigrationReport {
        projects: 2,
        tasks: 1,
        runs: 1,
    };
    assert_eq!(migrate_to_task_folders(&layout).unwrap(), report);
    assert_eq!(tree(t1.dir()), kept);
    assert_eq!(layout.task_folders().unwrap().len(), 4);
    assert_eq!(board(&layout).tasks.len(), 4);
    assert_eq!(
        todo_orders(&layout).last().unwrap(),
        &ids(&["t2", "t1", "t3", "t4"])
    );
    // The earlier backup is not overwritten.
    assert!(api.join("events.v1.jsonl").is_file());
    assert!(api.join("events.v1.2.jsonl").is_file());
    assert!(!layout.root().join("tasks.partial").exists());

    // Crash after the folder was moved in, before the journal got its `.new`.
    fs::remove_file(docs.join("events.jsonl")).unwrap();
    fs::rename(docs.join("events.v1.jsonl"), docs.join("events.jsonl")).unwrap();
    let report = MigrationReport {
        projects: 1,
        ..NOTHING
    };
    let orders = todo_orders(&layout).len();
    assert_eq!(migrate_to_task_folders(&layout).unwrap(), report);
    assert_eq!(todo_orders(&layout).len(), orders);
    assert_eq!(layout.task_folders().unwrap().len(), 4);
}

#[test]
fn an_unreadable_line_changes_nothing() {
    let bad = [
        "not json\n",
        r#"{"v":1,"seq":9,"ts":"2026-12-01T10:00:00Z","event":{"type":"later","task":"t3"}}
"#,
        r#"{"v":7,"seq":9,"ts":"2026-12-01T10:00:00Z","event":{}}
"#,
    ];
    for line in bad {
        let (_dir, layout) = fixture();
        let events = web_events();
        let journal = old_journal(&events[..2]) + line + &old_journal(&events[2..]);
        write(&layout.project_events(&"web".into()), &journal);
        let before = tree(layout.root());

        let err = migrate_to_task_folders(&layout).unwrap_err();
        assert!(
            matches!(
                err,
                StoreError::Corrupted { line: 3, .. } | StoreError::Upgrade { line: 3, .. }
            ),
            "{err}"
        );
        assert_eq!(tree(layout.root()), before);
    }
}

#[test]
fn a_cut_last_line_is_ignored() {
    let (_dir, layout) = fixture();
    let path = layout.project_events(&"web".into());
    let journal = old_journal(&web_events()) + "{\"v\":1,\"seq\":5,";
    write(&path, &journal);
    assert_eq!(migrate_to_task_folders(&layout).unwrap(), DONE);
    let backup = path.with_file_name("events.v1.jsonl");
    assert_eq!(fs::read_to_string(backup).unwrap(), journal);
}

#[test]
fn nothing_is_created_in_a_fresh_data_folder() {
    let dir = tempfile::tempdir().unwrap();
    let layout = DataLayout::new(dir.path().join("data"));
    assert_eq!(migrate_to_task_folders(&layout).unwrap(), NOTHING);
    assert!(!layout.root().exists());

    fs::create_dir_all(layout.project_dir(&"empty".into())).unwrap();
    let before = tree(layout.root());
    assert_eq!(migrate_to_task_folders(&layout).unwrap(), NOTHING);
    assert_eq!(tree(layout.root()), before);
}

/// Junctions need no privilege on Windows, symbolic links do.
#[cfg(windows)]
#[test]
fn junctions_are_not_followed() {
    let (_dir, layout) = fixture();
    let outside = tempfile::tempdir().unwrap();
    write(&outside.path().join("secret.txt"), "secret");
    let api = layout.project_dir(&"api".into());
    let link = api.join("executions").join("e1").join("link");
    let output = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .args([link.as_path(), outside.path()])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");

    assert_eq!(migrate_to_task_folders(&layout).unwrap(), DONE);
    let task = layout.new_task(&"t1".into(), "Login");
    assert!(!task.run_dir(&"e1".into()).join("link").exists());
    assert!(link.join("secret.txt").is_file());
}
