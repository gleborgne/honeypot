use super::*;

#[test]
fn an_old_progress_event_keeps_its_steps_without_results() {
    let raw = serde_json::json!({
        "type": "agent_progress", "agent": "dev-1", "step": "work",
        "progress": {"current": 1, "steps": [{"title": "Check the build", "status": "in_progress"}]}
    });
    let raw = ExecutionEvent::upgrade(3, raw).unwrap();
    assert_eq!(raw["progress"]["finished"], false);
    assert!(raw["progress"]["steps"][0].get("result").unwrap().is_null());
    let ExecutionEvent::AgentProgress { progress, .. } = serde_json::from_value(raw).unwrap()
    else {
        panic!("expected progress");
    };
    assert!(!progress.finished);
    assert_eq!(progress.steps[0].title, "Check the build");
    assert_eq!(progress.steps[0].result, None);
}

#[test]
fn envelope_roundtrip() {
    let env = EventEnvelope {
        v: TaskEvent::SCHEMA_VERSION,
        seq: 1,
        ts: Timestamp::UNIX_EPOCH,
        event: TaskEvent::TaskCreated {
            task: TaskId::from("t1"),
            title: "Add login".into(),
            groups: vec![],
            description: String::new(),
            success_criteria: vec!["Tests pass".into()],
            ticket_url: None,
            external_content: false,
            projects: vec![],
        },
    };
    let line = serde_json::to_string(&env).unwrap();
    assert!(line.contains(r#""type":"task_created""#));
    let back: EventEnvelope<TaskEvent> = serde_json::from_str(&line).unwrap();
    assert_eq!(back, env);
}

#[test]
fn journals_with_workstreams_still_read() {
    let read = |json| serde_json::from_value::<TaskEvent>(json).unwrap();
    let created = read(serde_json::json!({
        "type": "task_created", "task": "child", "title": "Old",
        "parent": {"project": "api", "task": "mother", "key": "website"},
    }));
    assert!(matches!(created, TaskEvent::TaskCreated { .. }));
    let sent = read(serde_json::json!({
        "type": "workstream_message_sent", "execution": "e1", "from": "lead", "text": "hi",
    }));
    assert_eq!(sent, TaskEvent::Retired {});
}

#[test]
fn a_run_names_the_agent_that_started_it() {
    let event = |origin| TaskEvent::ExecutionCreated {
        chat: None,
        execution: "e2".into(),
        project: "api".into(),
        orchestration: "dev".into(),
        origin,
    };
    let by_human = serde_json::to_value(event(None)).unwrap();
    assert!(by_human.get("origin").is_none(), "{by_human}");
    let by_agent = event(Some(RunOrigin {
        execution: "e1".into(),
        agent: "lead-1".into(),
        key: "docs".into(),
        title: "Write the docs".into(),
        prompt: "Document the API.".into(),
    }));
    let json = serde_json::to_value(&by_agent).unwrap();
    assert_eq!(json["origin"]["key"], "docs");
    assert_eq!(serde_json::from_value::<TaskEvent>(json).unwrap(), by_agent);
}

#[test]
fn v1_allow_always_is_upgraded_to_the_agent_scope() {
    let raw = serde_json::json!({
        "type": "permission_answered",
        "request": "r1",
        "decision": "allow_always",
    });
    let upgraded = ExecutionEvent::upgrade(1, raw).unwrap();
    let event: ExecutionEvent = serde_json::from_value(upgraded).unwrap();
    assert_eq!(
        event,
        ExecutionEvent::PermissionAnswered {
            request: RequestId::from("r1"),
            decision: PermissionDecision::AllowAlwaysAgent,
            device: None,
        }
    );
    // Other decisions and other events pass through unchanged.
    let once = serde_json::json!({
        "type": "permission_answered", "request": "r2", "decision": "allow_once",
    });
    assert_eq!(ExecutionEvent::upgrade(1, once.clone()).unwrap(), once);
    assert!(ExecutionEvent::upgrade(99, once).is_err());
}

#[test]
fn learn_scope_of_each_decision() {
    assert_eq!(PermissionDecision::AllowOnce.learn_scope(), None);
    assert_eq!(PermissionDecision::Deny.learn_scope(), None);
    assert!(!PermissionDecision::Deny.is_allow());
    assert_eq!(
        PermissionDecision::AllowAlwaysProject.learn_scope(),
        Some(LearnScope::Project)
    );
    assert_eq!(
        serde_json::to_value(PermissionDecision::AllowAlwaysAgent).unwrap(),
        "allow_always_agent"
    );
}

#[test]
fn older_task_lines_read_as_they_are() {
    let line = serde_json::json!({ "type": "task_closed" });
    for version in [1, 2, 3, 4, 5] {
        assert_eq!(TaskEvent::upgrade(version, line.clone()).unwrap(), line);
    }
    assert!(TaskEvent::upgrade(0, line.clone()).is_err());
    assert!(TaskEvent::upgrade(6, line).is_err());
}
