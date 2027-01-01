//! Journal + projection + snapshots, end to end on real files.

use std::fs::{self, OpenOptions};
use std::io::Write;

use honeypot_core::{
    ExecutionEvent, ExecutionState, ExecutionStatus, HumanAnswer, HumanRequestKind, KanbanColumn,
    PermissionDecision, Projection, StepState, TaskBoard, TaskEvent, TaskId, TaskState,
};
use honeypot_store::{DataLayout, EventLog, SnapshotStore, read_from};

fn execution_script() -> Vec<ExecutionEvent> {
    vec![
        ExecutionEvent::Started {
            task: "t1".into(),
            resolved_config: serde_json::json!({"orchestration": "default"}),
        },
        ExecutionEvent::StatusChanged {
            status: ExecutionStatus::Running,
            reason: None,
        },
        ExecutionEvent::StepStateChanged {
            step: "spec".into(),
            state: StepState::Running,
            reason: None,
        },
        ExecutionEvent::Checkpoint {
            step: "spec".into(),
            repo: "app".into(),
            git_ref: "refs/honeypot/e1/spec".into(),
        },
        ExecutionEvent::AgentMessage {
            step: "spec".into(),
            agent: "writer".into(),
            text: "Writing the spec".into(),
        },
        ExecutionEvent::PermissionRequested {
            request: "p1".into(),
            step: "spec".into(),
            agent: "writer".into(),
            tool: "Bash".into(),
            input: serde_json::json!({"command": "cargo test"}),
        },
        ExecutionEvent::PermissionAnswered {
            request: "p1".into(),
            decision: PermissionDecision::AllowOnce,
            device: None,
        },
        ExecutionEvent::ToolCall {
            step: "spec".into(),
            agent: "writer".into(),
            tool: "Bash".into(),
            input: serde_json::json!({"command": "cargo test"}),
            call_id: None,
        },
        ExecutionEvent::ArtifactWritten {
            step: "spec".into(),
            name: "spec.md".into(),
        },
        ExecutionEvent::StepStateChanged {
            step: "spec".into(),
            state: StepState::Succeeded,
            reason: None,
        },
        ExecutionEvent::HumanRequested {
            request: "r1".into(),
            step: "review".into(),
            kind: HumanRequestKind::Review,
            prompt: "Review the diff".into(),
            agent: None,
            options: Vec::new(),
            missing: Vec::new(),
        },
        ExecutionEvent::HumanAnswered {
            request: "r1".into(),
            answer: HumanAnswer::Reject {
                feedback: "Missing tests".into(),
            },
            by: Default::default(),
            source: None,
            device: None,
            message: None,
        },
        ExecutionEvent::CheckpointRestored {
            step: "spec".into(),
            repo: "app".into(),
            git_ref: "refs/honeypot/e1/spec".into(),
            safety_ref: None,
        },
        ExecutionEvent::HumanRequested {
            request: "r2".into(),
            step: "review".into(),
            kind: HumanRequestKind::Review,
            prompt: "Review again".into(),
            agent: None,
            options: Vec::new(),
            missing: Vec::new(),
        },
    ]
}

fn write_all(path: &std::path::Path, events: Vec<ExecutionEvent>) -> ExecutionState {
    let (mut log, _) = EventLog::<ExecutionEvent>::open(path).expect("open journal");
    let mut incremental = ExecutionState::default();
    for event in events {
        let envelope = log.append(event).expect("append event");
        incremental.apply(&envelope);
    }
    incremental
}

#[test]
fn replay_equals_incremental_apply() {
    let dir = tempfile::tempdir().unwrap();
    let layout = DataLayout::new(dir.path());
    let path = layout
        .new_task(&"t1".into(), "Login")
        .run_events(&"e1".into());

    let incremental = write_all(&path, execution_script());
    assert_eq!(
        KanbanColumn::from_execution(Some(incremental.status())),
        KanbanColumn::ToReview
    );

    let (_, events) = EventLog::<ExecutionEvent>::open(&path).unwrap();
    assert_eq!(ExecutionState::replay(&events), incremental);
    assert_eq!(
        ExecutionState::replay(&read_from(&path, 1).unwrap()),
        incremental
    );

    // A snapshot survives a JSON round trip unchanged.
    let json = serde_json::to_string(&incremental).unwrap();
    assert_eq!(
        serde_json::from_str::<ExecutionState>(&json).unwrap(),
        incremental
    );
}

#[test]
fn snapshot_plus_tail_equals_full_replay() {
    let dir = tempfile::tempdir().unwrap();
    let layout = DataLayout::new(dir.path());
    let task = layout.new_task(&"t1".into(), "Login");
    let path = task.run_events(&"e1".into());
    let snapshots = SnapshotStore::new(task.run_snapshots(&"e1".into()));

    let script = execution_script();
    let (head, tail) = script.split_at(6);
    let at_snapshot = write_all(&path, head.to_vec());
    snapshots.write(6, &at_snapshot).unwrap();
    let full = {
        let (mut log, events) = EventLog::<ExecutionEvent>::open(&path).unwrap();
        let mut state = ExecutionState::replay(&events);
        for event in tail {
            state.apply(&log.append(event.clone()).unwrap());
        }
        state
    };

    let restored = snapshots.restore::<ExecutionState>(&path).unwrap();
    assert_eq!(restored.from_snapshot, Some(6));
    assert_eq!(restored.seq, script.len() as u64);
    assert_eq!(restored.state, full);

    let (_, events) = EventLog::<ExecutionEvent>::open(&path).unwrap();
    let from_memory = snapshots
        .restore_from_events::<ExecutionState>(&events)
        .unwrap();
    assert_eq!(from_memory, restored);

    // No temporary file left behind.
    let names: Vec<_> = fs::read_dir(snapshots.dir())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(names, ["00000000000000000006.json"]);
}

#[test]
fn crash_in_the_middle_of_the_last_line() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("events.jsonl");
    let snapshots = SnapshotStore::new(dir.path().join("snapshots"));

    let state = write_all(&path, execution_script()[..4].to_vec());
    snapshots.write(4, &state).unwrap();

    // The service dies while writing event 5.
    let mut f = OpenOptions::new().append(true).open(&path).unwrap();
    f.write_all(br#"{"v":1,"seq":5,"ts":"2026-12-01T00:00:00Z","event":{"type":"agent_"#)
        .unwrap();
    drop(f);

    // Readers ignore the partial line, the writer repairs it on open.
    let restored = snapshots.restore::<ExecutionState>(&path).unwrap();
    assert_eq!((restored.seq, restored.state.clone()), (4, state.clone()));

    let (mut log, events) = EventLog::<ExecutionEvent>::open(&path).unwrap();
    assert_eq!(events.len(), 4);
    let next = log.append(execution_script()[4].clone()).unwrap();
    assert_eq!(next.seq, 5);

    let restored = snapshots.restore::<ExecutionState>(&path).unwrap();
    let mut expected = state;
    expected.apply(&next);
    assert_eq!(restored.state, expected);
    assert_eq!(restored.seq, 5);
}

#[test]
fn unusable_snapshots_fall_back_to_older_ones_or_full_replay() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("events.jsonl");
    let snapshots = SnapshotStore::new(dir.path().join("snapshots"));
    let script = execution_script();

    let at_3 = write_all(&path, script[..3].to_vec());
    snapshots.write(3, &at_3).unwrap();
    let (mut log, events) = EventLog::<ExecutionEvent>::open(&path).unwrap();
    let mut state = ExecutionState::replay(&events);
    for event in &script[3..8] {
        state.apply(&log.append(event.clone()).unwrap());
    }
    let at_8 = state.clone();
    snapshots.write(8, &at_8).unwrap();
    for event in &script[8..] {
        state.apply(&log.append(event.clone()).unwrap());
    }
    drop(log);
    let full = state;

    // 1. Newest snapshot corrupt (torn write): the older one is used.
    let newest = snapshots.dir().join("00000000000000000008.json");
    let bytes = fs::read(&newest).unwrap();
    fs::write(&newest, &bytes[..bytes.len() / 2]).unwrap();
    let restored = snapshots.restore::<ExecutionState>(&path).unwrap();
    assert_eq!(restored.from_snapshot, Some(3));
    assert_eq!(restored.state, full);

    // 2. A snapshot ahead of the journal (event missing) is ignored too.
    snapshots.write(999, &at_8).unwrap();
    let restored = snapshots.restore::<ExecutionState>(&path).unwrap();
    assert_eq!(restored.from_snapshot, Some(3));
    assert_eq!(restored.state, full);

    // 3. A snapshot from another state version is ignored.
    let old = snapshots.dir().join("00000000000000000003.json");
    let mut value: serde_json::Value = serde_json::from_slice(&fs::read(&old).unwrap()).unwrap();
    value["state_version"] = serde_json::json!(0);
    fs::write(&old, serde_json::to_vec(&value).unwrap()).unwrap();
    let restored = snapshots.restore::<ExecutionState>(&path).unwrap();
    assert_eq!(restored.from_snapshot, None);
    assert_eq!(restored.state, full);
    assert_eq!(restored.seq, script.len() as u64);

    // Pruning keeps the newest files and removes leftovers.
    fs::write(snapshots.dir().join("00000000000000000010.json.tmp"), b"x").unwrap();
    snapshots.prune(1).unwrap();
    assert_eq!(snapshots.list().unwrap(), [999]);
    assert_eq!(fs::read_dir(snapshots.dir()).unwrap().count(), 1);
}

#[test]
fn the_board_is_read_from_the_task_folders() {
    let dir = tempfile::tempdir().unwrap();
    let layout = DataLayout::new(dir.path());
    for (task, title) in [("t1", "Login"), ("t2", "Logout")] {
        let folder = layout.new_task(&task.into(), title);
        let (mut log, _) = EventLog::<TaskEvent>::open(folder.events()).unwrap();
        log.append(TaskEvent::TaskCreated {
            task: task.into(),
            title: title.into(),
            projects: vec!["p".into()],
            groups: vec![],
            description: String::new(),
            success_criteria: vec![],
            ticket_url: None,
            external_content: false,
        })
        .unwrap();
        if task == "t1" {
            log.append(TaskEvent::ExecutionCreated {
                chat: None,
                execution: "e1".into(),
                project: "p".into(),
                orchestration: "default".into(),
                origin: None,
            })
            .unwrap();
            write_all(&folder.run_events(&"e1".into()), execution_script());
        }
    }

    let folders = layout.task_folders().unwrap();
    assert_eq!(folders.len(), 2);
    let states: Vec<TaskState> = folders
        .iter()
        .map(|folder| {
            let snapshots = SnapshotStore::new(folder.snapshots());
            let restored = snapshots.restore::<TaskState>(&folder.events()).unwrap();
            snapshots.write(restored.seq, &restored.state).unwrap();
            let again = snapshots.restore::<TaskState>(&folder.events()).unwrap();
            assert_eq!(again.state, restored.state);
            restored.state
        })
        .collect();
    let board = TaskBoard::new(states, &[], &Default::default());

    let status_of = |e: &honeypot_core::ExecutionId| {
        folders.iter().find_map(|folder| {
            let events = read_from(folder.run_events(e), 1).unwrap();
            (!events.is_empty()).then(|| ExecutionState::replay(&events).status())
        })
    };
    assert_eq!(
        board.kanban_column(&TaskId::from("t1"), status_of),
        Some(KanbanColumn::ToReview)
    );
    assert_eq!(
        board.kanban_column(&TaskId::from("t2"), status_of),
        Some(KanbanColumn::Todo)
    );
}
