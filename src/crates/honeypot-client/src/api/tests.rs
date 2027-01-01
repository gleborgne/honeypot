use super::*;

fn ts(s: &str) -> Timestamp {
    s.parse().unwrap()
}

const FLOW: &str = r#"{"name": "fake-flow", "description": "Plan then review", "steps": [
        {"id": "spec", "type": "agent", "agent": "fake-analyst"},
        {"id": "plan-review", "type": "human_gate", "kind": "review"},
        {"id": "impl", "type": "supervised", "supervisor": "boss", "allowed_agents": ["dev"]}
    ]}"#;

fn execution_json() -> Value {
    json!({
        "id": "e1", "project": "demo", "task": "t1", "orchestration": "fake-flow",
        "status": "waiting_review", "reason": null, "live": true,
        "steps": {
            "spec": {"state": "succeeded", "reason": null, "updated_at": "2026-12-01T10:05:00Z",
                "started_at": "2026-12-01T10:01:00Z", "ended_at": "2026-12-01T10:05:00Z"},
            "plan-review": {"state": "waiting_human", "reason": null, "updated_at": "2026-12-01T10:06:00Z",
                "started_at": "2026-12-01T10:05:00Z"},
            "plan-review.inner": {"state": "running", "reason": null, "updated_at": "2026-12-01T10:06:00Z"}
        },
        "pending": [{
            "request": "r1", "step": "plan-review", "kind": "review", "prompt": "Check plan.md",
            "agent": null, "tool": null, "input": null, "seq": 7,
            "requested_at": "2026-12-01T10:06:00Z"
        }],
        "artifacts": [{"step": "spec", "name": "plan.md", "seq": 5, "written_at": "2026-12-01T10:05:00Z"}],
        "checkpoints": [{"step": "spec", "repo": "app", "git_ref": "abc", "seq": 2, "created_at": "2026-12-01T10:01:00Z"}],
        "started_at": "2026-12-01T10:00:00Z",
        "updated_at": "2026-12-01T10:06:00Z"
    })
}

fn task_json(id: &str, depends_on: &[&str], blocked: bool) -> Value {
    json!({
        "id": id, "project": "demo", "project_name": "Demo app", "title": format!("Task {id}"), "description": "",
        "success_criteria": ["It works"], "ticket_url": null, "external_content": false,
        "depends_on": depends_on, "blocked": blocked, "column": "to_review",
        "latest_execution": "e1", "status": "waiting_review",
        "created_at": "2026-12-01T09:00:00Z", "updated_at": "2026-12-01T09:00:00Z"
    })
}

#[test]
fn execution_view_follows_the_orchestration_order() {
    let exec: ApiExecution = serde_json::from_value(execution_json()).unwrap();
    let def: Value = serde_json::from_str(FLOW).unwrap();
    let view = execution_view(&exec, Some(&def), ts("2026-12-01T10:10:00Z"));
    let ids: Vec<&str> = view.steps.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["spec", "plan-review", "impl"]);
    assert_eq!(view.steps[0].state, StepState::Succeeded);
    assert_eq!(view.steps[1].kind, StepKind::HumanGate);
    assert_eq!(view.steps[2].state, StepState::Queued);
    assert_eq!(view.steps[0].started_at, Some(ts("2026-12-01T10:01:00Z")));
    assert_eq!(view.steps[0].ended_at, Some(ts("2026-12-01T10:05:00Z")));
    assert_eq!(view.steps[1].started_at, Some(ts("2026-12-01T10:05:00Z")));
    assert_eq!(view.steps[1].ended_at, None);
    assert_eq!(view.steps[2].started_at, None);
    assert_eq!(view.steps[2].detail, "boss → dev");
    assert_eq!(view.current_step, 1);
    assert_eq!(view.minutes, 10);
    assert_eq!(view.repos, ["app"]);
    assert_eq!(view.checkpoints[0].minutes_ago, 9);
    assert_eq!(view.artifacts.last().unwrap().produced_by, Producer::Engine);
    assert_eq!(
        view.artifacts[0].produced_by,
        Producer::Agent("spec".into())
    );
}

#[test]
fn steps_without_definition_come_from_the_records() {
    let exec: ApiExecution = serde_json::from_value(execution_json()).unwrap();
    let steps = step_views(&exec, None);
    let ids: Vec<&str> = steps.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["plan-review", "spec"]);
}

#[test]
fn task_card_carries_progress_badges_and_dependency() {
    let exec: ApiExecution = serde_json::from_value(execution_json()).unwrap();
    let def: Value = serde_json::from_str(FLOW).unwrap();
    let first: ApiTask = serde_json::from_value(task_json("t0", &[], false)).unwrap();
    let task: ApiTask = serde_json::from_value(task_json("t1", &["t0"], true)).unwrap();
    let all = vec![first, task.clone()];
    let card = task_card(
        &task,
        Some(&exec),
        Some(&def),
        &all,
        ts("2026-12-01T10:10:00Z"),
    );
    assert_eq!(card.orchestration, "fake-flow");
    assert_eq!(card.project_label(), "Demo app");
    assert_eq!(card.status, Some(ExecutionStatus::WaitingReview));
    assert_eq!((card.steps_done, card.steps_total), (1, 3));
    assert_eq!(card.human_step, Some(1));
    assert_eq!(card.current_step.as_deref(), Some("plan-review"));
    assert_eq!(card.badges, [Badge::BlockedBy(1), Badge::InReviewStep]);
    assert_eq!(card.depends_on_title.as_deref(), Some("Task t0"));
    let counters = counters(&all, None);
    assert_eq!((counters.running, counters.queued), (0, 0));
    assert_eq!(active_tasks(&all, &ProjectId::from("demo")), 2);
}

#[test]
fn kanban_json_flattens_the_columns() {
    let kanban: ApiKanban = serde_json::from_value(json!({
        "project": null,
        "columns": [
            {"column": "todo", "tasks": [task_json("a", &[], false)]},
            {"column": "in_progress", "tasks": []},
            {"column": "to_review", "tasks": [task_json("b", &[], false)]}
        ]
    }))
    .unwrap();
    let ids: Vec<String> = kanban.tasks().iter().map(|t| t.id.to_string()).collect();
    assert_eq!(ids, ["a", "b"]);
}

#[test]
fn inbox_items_become_decisions() {
    let inbox: ApiInbox = serde_json::from_value(json!({
        "items": [
            {"request": "r1", "step": "dev", "kind": "permission", "prompt": null,
             "agent": "dev", "tool": "Bash", "input": {"command": "npm test"}, "seq": 3,
             "requested_at": "2026-12-01T10:00:00Z", "execution": "e1", "project": "demo",
             "task": "t1", "task_title": "Login"},
            {"request": "r2", "step": "ask", "kind": "ask_human", "prompt": "Which DB?",
             "seq": 4, "requested_at": "2026-12-01T10:02:00Z", "execution": "e1",
             "project": "demo", "task": "t1", "task_title": null}
        ],
        "proposals": []
    }))
    .unwrap();
    let now = ts("2026-12-01T10:05:00Z");
    let first = decision(&inbox.items[0], now);
    assert_eq!(first.minutes_ago, 5);
    assert_eq!(
        first.body,
        DecisionBody::Permission {
            agent: "dev".into(),
            command: "Bash: npm test".into(),
            reason: String::new(),
            tool: "Bash".into(),
            input: json!({"command": "npm test"}),
        }
    );
    let second = decision(&inbox.items[1], now);
    assert_eq!(second.task_title, "");
    assert!(matches!(second.body, DecisionBody::Question { ref text, .. } if text == "Which DB?"));
}

#[test]
fn alerts_and_overdue_are_read_and_an_older_service_still_works() {
    let inbox: ApiInbox = serde_json::from_value(json!({
        "items": [
            {"request": "r1", "step": "dev", "kind": "ask_human", "prompt": "?", "seq": 1,
             "requested_at": "2026-12-01T05:00:00Z", "execution": "e1", "project": "demo",
             "task": "t1", "overdue": true},
            {"request": "r2", "step": "dev", "kind": "ask_human", "prompt": "?", "seq": 2,
             "requested_at": "2026-12-01T10:00:00Z", "execution": "e1", "project": "demo",
             "task": "t1"}
        ],
        "alerts": [
            {"id": "a1", "rule": "repeated_error", "execution": "e1", "project": "demo",
             "task": "t1", "task_title": "Login", "step": "tests", "agent": "dev",
             "since": "2026-12-01T10:00:00Z",
             "details": {"count": 4, "error": "test x failed"}},
            {"id": "a2", "rule": "from_the_future", "execution": "e1", "project": "demo",
             "task": "t1", "since": "2026-12-01T10:00:00Z"},
            {"id": "a3", "rule": "no_progress", "execution": "e2", "project": "demo",
             "task": "t2", "since": "2026-12-01T09:40:00Z", "agent": null,
             "details": {"minutes": 25}}
        ]
    }))
    .unwrap();
    let now = ts("2026-12-01T10:05:00Z");
    assert!(decision(&inbox.items[0], now).overdue);
    assert!(!decision(&inbox.items[1], now).overdue);
    let alerts: Vec<Decision> = inbox
        .alerts
        .iter()
        .filter_map(|a| alert_decision(a, now))
        .collect();
    // The unknown rule is skipped.
    assert_eq!(alerts.len(), 2);
    assert_eq!(alerts[0].id.as_str(), "a1");
    assert_eq!(alerts[0].minutes_ago, 5);
    assert_eq!(alerts[0].step.as_str(), "tests");
    assert_eq!(
        alerts[0].body,
        DecisionBody::StuckAlert {
            rule: StallRule::RepeatedError,
            agent: Some("dev".into()),
            details: StallDetails {
                count: Some(4),
                error: Some("test x failed".into()),
                ..StallDetails::default()
            },
        }
    );
    assert!(matches!(
        alerts[1].body,
        DecisionBody::StuckAlert { agent: None, .. }
    ));
    // An older service sends neither `alerts` nor `overdue`.
    let old: ApiInbox = serde_json::from_value(json!({"items": []})).unwrap();
    assert!(old.alerts.is_empty());
}

#[test]
fn answers_map_to_the_api_bodies() {
    let body = |answer: Answer, comment: Option<&str>| {
        answer_body(&AnswerRequest {
            answer,
            comment: comment.map(str::to_owned),
            words: ReviewWords::default(),
        })
    };
    assert_eq!(
        body(Answer::Allow(PermissionScope::Project), None).unwrap(),
        json!({"decision": "allow_always_project"})
    );
    assert_eq!(
        body(Answer::Allow(PermissionScope::Agent), None).unwrap(),
        json!({"decision": "allow_always_agent"})
    );
    assert_eq!(
        body(
            Answer::AllowFolder(PermissionScope::Project, "/tmp".into()),
            None
        )
        .unwrap(),
        json!({"decision": "allow_always_project", "folder": "/tmp"})
    );
    assert_eq!(
        body(Answer::RequestChanges, Some("redo")).unwrap(),
        json!({"kind": "reject", "feedback": "redo"})
    );
    assert_eq!(
        body(Answer::Approve, Some("  ")).unwrap(),
        json!({"kind": "approve", "comment": null})
    );
    assert_eq!(
        body(Answer::Reply("yes".into()), None).unwrap(),
        json!({"kind": "reply", "text": "yes"})
    );
    assert_eq!(body(Answer::PauseTask, None), None);
}

#[test]
fn workspace_and_checkpoints_of_an_execution() {
    let mut raw = execution_json();
    raw["checkpoints"] = json!([
        {"step": "spec", "repo": "app", "git_ref": "a1", "created_at": "2026-12-01T10:01:00Z"},
        {"step": "spec", "repo": "lib", "git_ref": "b1", "created_at": "2026-12-01T10:01:00Z"},
        {"step": "impl", "repo": "app", "git_ref": "a2", "created_at": "2026-12-01T10:07:00Z"},
        {"step": "spec", "repo": "app", "git_ref": "a3", "created_at": "2026-12-01T10:08:00Z"}
    ]);
    raw["workspace"] = json!({"mode": "current_branch", "repos": [
        {"name": "app", "branch": "main", "workdir": "/w/app"},
        {"name": "lib", "branch": "main", "workdir": "/w/lib"}
    ]});
    let exec: ApiExecution = serde_json::from_value(raw).unwrap();
    let view = execution_view(&exec, None, ts("2026-12-01T10:10:00Z"));
    assert_eq!(view.mode, WorkMode::CurrentBranch);
    assert_eq!(view.branch.as_deref(), Some("main"));
    assert_eq!(view.repos, ["app", "lib"]);
    // One per step, newest first; the id is the step to go back before.
    let ids: Vec<&str> = view.checkpoints.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["spec", "impl"]);
    assert_eq!(view.checkpoints[0].minutes_ago, 2);
    assert_eq!(
        view.checkpoints[1].label,
        CheckpointLabel::BeforeStep("impl".into())
    );
    // Without a workspace (older journal): the worktree mode, repos from the checkpoints.
    let old: ApiExecution = serde_json::from_value(execution_json()).unwrap();
    let view = execution_view(&old, None, ts("2026-12-01T10:10:00Z"));
    assert_eq!((view.mode, view.branch.clone()), (WorkMode::Worktree, None));
    assert_eq!(view.repos, ["app"]);
}

#[test]
fn lanes_follow_the_agents_and_their_tool_calls() {
    let call = |agent: &str, tool: &str| ExecutionEvent::ToolCall {
        step: "dev".into(),
        agent: agent.into(),
        tool: tool.into(),
        input: Value::Null,
        call_id: None,
    };
    let mut activity = AgentActivity::default();
    for event in [
        call("dev", "Read"),
        call("dev", "Grep"),
        call("dev", "Edit"),
        call("dev", "Bash"),
        call("boss", "mcp__honeypot__list_agents"),
    ] {
        activity.record(&event);
    }
    let agents: ApiAgents = serde_json::from_value(json!({"execution": "e1", "live": true,
        "agents": [
            {"id": "a1", "name": "boss", "step": "dev", "role": "supervisor", "status": "running", "harness": "claude", "last_activity_at": "2026-12-02T10:00:00Z"},
            {"id": "a2", "name": "dev", "step": "dev", "role": "sub_agent", "status": "running", "harness": "codex"},
            {"id": "a3", "name": "qa", "step": "dev", "role": "sub_agent", "status": "queued", "harness": "claude"},
            {"id": "a4", "name": "old", "step": "spec", "role": "step", "status": "succeeded"}
        ]}))
    .unwrap();
    let lanes = lanes(&agents.agents, &activity, &["boss".to_owned()]);
    assert_eq!(lanes.len(), 4);
    assert!(matches!(lanes[0].status, LaneStatus::WaitingFor(_)));
    assert_eq!(lanes[0].blocks, [(BlockKind::Mcp, 1)]);
    assert_eq!(lanes[1].harness, "codex");
    assert_eq!(
        lanes[1].blocks,
        [
            (BlockKind::Read, 2),
            (BlockKind::Write, 1),
            (BlockKind::Command, 1)
        ]
    );
    assert_eq!(lanes[1].status, LaneStatus::RunningTests);
    assert_eq!(lanes[2].status, LaneStatus::WaitingFor("claude".into()));
    assert!(lanes[2].blocks.is_empty());
    assert_eq!(lanes[3].status, LaneStatus::Finished);
    assert_eq!(
        lanes[0].last_activity,
        Some("2026-12-02T10:00:00Z".parse().unwrap())
    );
    assert_eq!(lanes[3].last_activity, None);
}

#[test]
fn lanes_of_an_ended_execution_are_finished() {
    // As the service rebuilds them from the journal once the execution is over.
    let agents: ApiAgents = serde_json::from_value(json!({"execution": "e1", "live": false,
        "agents": [
            {"id": "lead-1", "name": "lead", "step": "dev", "role": "supervisor", "status": "succeeded", "harness": "claude"},
            {"id": "dev-2", "name": "dev", "step": "dev", "role": "sub_agent", "status": "failed", "parent": "lead-1", "harness": "codex"}
        ]}))
    .unwrap();
    let lanes = lanes(&agents.agents, &AgentActivity::default(), &[]);
    assert_eq!(lanes.len(), 2);
    assert!(lanes.iter().all(|l| l.status == LaneStatus::Finished));
    assert_eq!(lanes[1].harness, "codex");
}

#[test]
fn harness_usage_and_planned_launches() {
    let harnesses: ApiHarnesses = serde_json::from_value(json!({"total_limit": 4, "running": 3,
        "harnesses": [
            {"quota": "claude", "harness": "claude", "account": null, "running": 2, "waiting": 0, "queued": 1, "limit": 3, "paused": false},
            {"quota": "codex/work", "harness": "codex", "account": "work", "running": 1, "waiting": 0, "queued": 0, "limit": null, "paused": false}
        ]}))
    .unwrap();
    let counters = counters(&[], Some(&harnesses));
    assert_eq!(
        counters.harnesses,
        [
            HarnessUsage {
                name: "claude".into(),
                used: 2,
                total: 3
            },
            HarnessUsage {
                name: "codex/work".into(),
                used: 1,
                total: 1
            }
        ]
    );
    assert!(super::counters(&[], None).harnesses.is_empty());

    let now = ts("2026-12-01T10:00:00Z");
    assert_eq!(
        parse_local_time("2026-12-02T08:00:00Z", now).unwrap(),
        ts("2026-12-02T08:00:00Z")
    );
    let local = parse_local_time("2026-12-02 09:00", now).unwrap();
    assert_eq!(
        local
            .to_zoned_datetime(TimeZone::system())
            .strftime("%Y-%m-%d %H:%M")
            .to_string(),
        "2026-12-02 09:00"
    );
    assert!(parse_local_time("09:30", now).is_ok());
    assert_eq!(
        parse_local_time(" tomorrow ", now),
        Err(ClientError::BadDate("tomorrow".into()))
    );

    let mut raw = task_json("t1", &[], false);
    raw["scheduled"] = json!({"at": "2026-12-02T08:00:00Z", "orchestration": "fake-flow",
        "mode": "worktree", "repos": null, "scheduled_at": "2026-12-01T09:00:00Z"});
    let task: ApiTask = serde_json::from_value(raw).unwrap();
    let card = task_card(&task, None, None, std::slice::from_ref(&task), now);
    assert_eq!(card.badges, [Badge::Scheduled(ts("2026-12-02T08:00:00Z"))]);
}

#[test]
fn errors_keep_the_api_code() {
    assert_eq!(error_from(401, ""), ClientError::Unauthorized);
    assert_eq!(
        error_from(
            409,
            r#"{"error": {"code": "execution_active", "message": "busy"}}"#
        ),
        ClientError::Api {
            code: "execution_active".into(),
            message: "busy".into()
        }
    );
    assert_eq!(
        error_from(500, "oops"),
        ClientError::BadResponse("HTTP 500".into())
    );
}

#[test]
fn a_run_that_cannot_finish_says_which_step_where_and_what_is_missing() {
    let refusal = |missing: &str, name: &str| {
        let body = json!({"error": {"code": "cannot_finish", "message": "in English",
            "step": "review.pr", "repo": "web", "missing": missing, "name": name}});
        error_from(422, &body.to_string()).to_string()
    };
    for (missing, name) in [
        ("no_remote", ""),
        ("local_folder", ""),
        ("unsupported_host", "gitlab.com"),
        ("missing_program", "gh"),
        ("repo_left_out", ""),
    ] {
        let text = refusal(missing, name);
        for part in ["review.pr", "web", name] {
            assert!(text.contains(part), "{missing}: {text}");
        }
        assert!(!text.contains("%{"), "{text}");
    }
    assert!(refusal("wait_ci", "").contains("review.pr"));
    // A reason of a newer service: a general sentence, never the English message.
    let unknown = refusal("moon_phase", "");
    assert!(
        !unknown.contains("in English") && !unknown.contains("moon"),
        "{unknown}"
    );
}

#[test]
fn a_refused_launch_names_every_step_that_cannot_succeed() {
    let body = json!({"error": {"code": "cannot_finish", "message": "in English", "problems": [
        {"step": "push", "repo": "web", "missing": "no_remote", "name": ""},
        {"step": "ci", "repo": "", "missing": "wait_ci", "name": ""}]}});
    let text = error_from(422, &body.to_string()).to_string();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 3, "{text}");
    assert!(lines[1].contains("push") && lines[1].contains("web"));
    assert!(lines[2].contains("ci") && !text.contains("%{"), "{text}");
}

#[test]
fn journal_events_become_log_lines() {
    let envelope: EventEnvelope<ExecutionEvent> = serde_json::from_value(json!({
        "v": 1, "seq": 3, "ts": "2026-12-01T10:00:00Z",
        "event": {"type": "tool_call", "step": "dev", "agent": "dev-1", "tool": "Bash",
                  "input": {"command": "cargo test"}}
    }))
    .unwrap();
    let entry = log_entry(&envelope).unwrap();
    assert_eq!(entry.kind, LogKind::Command);
    // The agent has its own column: the text no longer repeats it.
    assert_eq!(entry.text, "Bash  cargo test");
    assert_eq!(entry.agent.as_deref(), Some("dev-1"));
    assert_eq!(entry.step.as_deref(), Some("dev"));
    assert_eq!(entry.fact, LogFact::Ran("cargo test".into()));
    assert_eq!(entry.time.len(), 5);

    let message: EventEnvelope<ExecutionEvent> = serde_json::from_value(json!({
        "v": 1, "seq": 4, "ts": "2026-12-01T10:00:00Z",
        "event": {"type": "agent_message", "step": "dev", "agent": "dev-1",
                  "text": "Done.\nAll green."}
    }))
    .unwrap();
    let entry = log_entry(&message).unwrap();
    assert_eq!(entry.kind, LogKind::Message);
    assert_eq!(entry.text, "Done.…");

    let started: EventEnvelope<ExecutionEvent> = serde_json::from_value(json!({
        "v": 1, "seq": 1, "ts": "2026-12-01T10:00:00Z",
        "event": {"type": "started", "task": "t1", "resolved_config": {}}
    }))
    .unwrap();
    assert!(log_entry(&started).is_none());
}

#[test]
fn unified_diff_is_parsed_with_line_numbers() {
    let text = "diff --git a/src/a.rs b/src/a.rs\nindex 1..2 100644\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -3,3 +3,4 @@ fn main\n keep\n-old\n+new\n+more\n tail\ndiff --git a/README.md b/README.md\nnew file mode 100644\n--- /dev/null\n+++ b/README.md\n@@ -0,0 +1 @@\n+hello\n";
    let diff = parse_diff(text);
    assert_eq!(diff.files.len(), 2);
    let a = &diff.files[0];
    assert_eq!(a.path, "src/a.rs");
    assert_eq!((a.added, a.removed), (2, 1));
    assert_eq!(a.lines[0].kind, DiffKind::Hunk);
    assert_eq!(a.lines[1].old_no, Some(3));
    assert_eq!(a.lines[2].kind, DiffKind::Removed);
    assert_eq!(a.lines[2].old_no, Some(4));
    assert_eq!(a.lines[3].new_no, Some(4));
    assert_eq!(a.lines[5].new_no, Some(6));
    assert_eq!(diff.files[1].path, "README.md");
    assert_eq!(diff.files[1].lines[1].new_no, Some(1));
    let stats = diff_stats(&diff);
    assert_eq!((stats.files, stats.added, stats.removed), (2, 3, 1));
}

#[test]
fn a_removed_line_that_looks_like_a_header_is_kept() {
    let text = "diff --git a/a b.sql b/a b.sql\n--- a/a b.sql\t\n+++ b/a b.sql\t\n@@ -1,2 +1,2 @@\n--- old\n+++ b/new\n end\n";
    let diff = parse_diff(text);
    let file = &diff.files[0];
    assert_eq!(file.path, "a b.sql");
    assert_eq!((file.added, file.removed), (1, 1));
    assert_eq!(file.lines[1].text, "-- old");
    assert_eq!(file.lines[2].text, "++ b/new");
}

#[test]
fn agents_map_to_settings() {
    let entry: ApiCatalogEntry = serde_json::from_value(json!({
        "name": "dev", "scope": "project", "path": "agents/dev.yaml",
        "definition": {"name": "dev", "harness": "claude", "model": "sonnet",
                       "permissions": {"edit_files": "workspace"}}
    }))
    .unwrap();
    let agent = agent_setting(&entry);
    assert_eq!(agent.harness, "claude");
    assert_eq!(agent.permissions, PermissionProfile::WriteWorktree);
    assert_eq!(agent.scope, Scope::Project);
    assert_eq!(
        permission_profile(Some(&json!({"run_commands": ["cargo *"]}))),
        PermissionProfile::ReadPlusTools
    );
    assert_eq!(permission_profile(None), PermissionProfile::ReadOnly);
}

#[test]
fn agent_detail_reads_every_field_and_flags_unsupported_ones() {
    let entry: ApiCatalogEntry = serde_json::from_value(json!({
        "name": "dev", "scope": "project", "path": "agents\\dev.yaml",
        "definition": {
            "name": "dev", "harness": "codex", "model": "gpt-5", "effort": "high",
            "instructions": "Write Rust.", "skills": ["rust"],
            "user_settings": false,
            "tools": {"allow": ["Read"], "deny": ["WebSearch"]},
            "permissions": {"run_commands": ["cargo *"], "edit_files": "workspace"},
            "mcp_servers": [
                {"name": "git", "command": "uvx", "args": ["mcp-git"]},
                {"name": "docs", "type": "http", "url": "https://x.test/mcp"}
            ]
        }
    }))
    .unwrap();
    let diagnostics = vec![
        ApiDiagnostic {
            severity: "warning".into(),
            path: Some("agents/dev.yaml".into()),
            message: "careful".into(),
        },
        ApiDiagnostic {
            severity: "error".into(),
            path: Some("agents/other.yaml".into()),
            message: "elsewhere".into(),
        },
    ];
    let agent = agent_detail(&entry, &diagnostics);
    assert_eq!(agent.scope, Scope::Project);
    assert_eq!(agent.effort.as_deref(), Some("high"));
    assert_eq!(
        agent.permissions,
        vec![
            ("edit_files".to_owned(), "workspace".to_owned()),
            ("run_commands".to_owned(), "cargo *".to_owned())
        ]
    );
    assert_eq!(agent.mcp_servers[0].target, "uvx mcp-git");
    assert_eq!(agent.mcp_servers[1].transport, "http");
    assert_eq!(agent.tools_allow, Some(vec!["Read".to_owned()]));
    assert_eq!(agent.diagnostics, vec!["careful".to_owned()]);
    // Codex honours MCP servers and `tools.deny` only.
    assert_eq!(
        agent.unsupported,
        vec!["skills", "tools.allow", "user_settings"]
    );
    let claude = ApiCatalogEntry {
        definition: json!({"harness": "claude", "skills": ["x"]}),
        ..entry
    };
    let agent = agent_detail(&claude, &[]);
    assert!(agent.unsupported.is_empty());
    assert!(agent.user_settings);
    assert_eq!(agent.tools_allow, None);
}

#[test]
fn orchestration_summary_reads_the_definition() {
    let entry = ApiCatalogEntry {
        name: "fake-flow".into(),
        scope: "root".into(),
        path: "orchestrations/fake-flow.yaml".into(),
        definition: serde_json::from_str(FLOW).unwrap(),
    };
    let summary = orchestration_summary(&entry, None, true);
    assert_eq!(summary.description, "Plan then review");
    assert_eq!(summary.steps.len(), 3);
    assert_eq!(summary.scope, Scope::Global);
    assert!(summary.yaml.contains("fake-analyst"));
}

#[test]
fn sessions_and_transcripts_are_read_and_unknown_entries_skipped() {
    let session: ApiSession = serde_json::from_value(json!({
        "agent": "dev-1", "name": "dev", "step": "implementation", "harness": "claude",
        "model": "sonnet", "started_at": "2026-05-01T10:00:00Z", "messages": 3,
        "controls": { "stop_turn": true, "access_mode": true, "model": true, "effort": false },
        "settings": { "mode": "edit_freely", "model": "opus" },
        "full_access": true,
        "context": { "tokens": 1200 },
        "quota": "claude/work", "suggestion": "push it",
        "live": { "busy": true, "accepts_images": true, "queues_mid_turn": false,
                  "model": "opus", "effort": null, "signed_out": true, "out_of_credit": true }
    }))
    .unwrap();
    let session = agent_session(session);
    assert_eq!(
        session.conversation,
        ConversationState {
            controls: SessionControls {
                stop_turn: true,
                access_mode: true,
                model: true,
                ..SessionControls::default()
            },
            settings: SessionSettings {
                mode: AccessMode::EditFreely,
                model: Some("opus".into()),
                effort: None,
            },
            full_access: true,
            model: Some("opus".into()),
            effort: None,
            context: ContextUse {
                tokens: Some(1200),
                window: None,
            },
            quota: Some("claude/work".into()),
            suggestion: Some("push it".into()),
        }
    );
    assert_eq!(session.agent, "dev-1");
    assert_eq!(session.model.as_deref(), Some("sonnet"));
    assert_eq!(
        session.live,
        Some(LiveSession {
            busy: true,
            accepts_images: true,
            queues_mid_turn: false,
            signed_out: true,
            out_of_credit: true,
        })
    );

    let transcript: ApiTranscript = serde_json::from_value(json!({
        "agent": "dev-1",
        "live": null,
        "next": { "model": "opus", "effort": "high" },
        "entries": [
            { "seq": 1, "ts": "2026-05-01T10:00:00Z", "kind": "session_started", "step": "implementation", "name": "dev", "harness": "claude" },
            { "seq": 2, "ts": "2026-05-01T10:00:01Z", "kind": "a_kind_from_the_future" },
            { "seq": 3, "ts": "2026-05-01T10:00:02Z", "kind": "agent_message", "text": "Done." },
            { "seq": 4, "ts": "2026-05-01T10:00:03Z", "kind": "human_message", "id": "m1",
              "text": "Thanks", "delivery": "next_turn", "delivered": false }
        ]
    }))
    .unwrap();
    let transcript = agent_transcript(transcript);
    assert_eq!(transcript.live, None);
    assert_eq!(
        transcript.conversation,
        ConversationState {
            model: Some("opus".into()),
            effort: Some("high".into()),
            ..ConversationState::default()
        },
        "it does not work: what it goes on with; an older service supports nothing"
    );
    let seqs: Vec<u64> = transcript.entries.iter().map(|e| e.seq).collect();
    assert_eq!(seqs, [1, 3, 4]);
    assert!(matches!(
        &transcript.entries[2].item,
        TranscriptItem::HumanMessage {
            delivery: MessageDelivery::NextTurn,
            delivered: false,
            ..
        }
    ));
}

#[test]
fn message_body_sends_images_in_base64() {
    let mut message = OutgoingMessage {
        text: "Look".into(),
        images: vec![ImageAttachment {
            name: "image-1.png".into(),
            media_type: "image/png".into(),
            bytes: b"abc".to_vec(),
        }],
        hold: false,
        id: None,
    };
    assert_eq!(
        message_body(&message),
        json!({ "text": "Look", "images": [{ "media_type": "image/png", "data": "YWJj" }] })
    );
    message.hold = true;
    assert_eq!(message_body(&message)["hold"], json!(true));
}

#[test]
fn a_verdict_artifact_becomes_a_verdict_with_its_criteria() {
    let v = parse_verdict(
        r#"{"verdict":"changes_requested","agent":"rev","points":["no test"],
                "criteria":[{"criterion":"A","met":true,"comment":""},
                            {"criterion":"B","met":false,"comment":"broken"}]}"#,
    )
    .unwrap();
    assert_eq!(v.kind, VerdictKind::ChangesRequested);
    assert_eq!(v.agent, "rev");
    assert_eq!(v.points, vec!["no test"]);
    assert_eq!(v.criteria[0].proof, Proof::VerifiedBy("rev".into()));
    assert_eq!(v.criteria[0].comment, None);
    assert_eq!(v.criteria[1].proof, Proof::NotMet("rev".into()));
    assert_eq!(v.criteria[1].comment.as_deref(), Some("broken"));
    // Anything else is no verdict: nothing is invented.
    assert!(parse_verdict("not json").is_none());
    assert!(parse_verdict(r#"{"verdict":"maybe"}"#).is_none());
}

#[test]
fn the_latest_verdict_artifact_is_found_in_a_scope_too() {
    let art = |name: &str| ApiArtifact {
        step: StepId::from("s"),
        name: name.into(),
    };
    assert_eq!(verdict_artifact(&[art("summary.md")]), None);
    assert_eq!(
        verdict_artifact(&[art("verdict"), art("sub/verdict")]).as_deref(),
        Some("sub/verdict")
    );
}

#[test]
fn proposals_are_answered_on_their_own_routes() {
    let id = RequestId::from("p1");
    let edits = ProposalEdits {
        title: "T".into(),
        description: "D".into(),
        criteria: vec!["c".into()],
    };
    let (path, body) = proposal_call(&id, &Answer::AcceptProposal(edits)).unwrap();
    assert_eq!(path, "/proposals/p1/accept");
    assert_eq!(
        body,
        json!({"title": "T", "description": "D", "success_criteria": ["c"]})
    );
    let (path, _) = proposal_call(&id, &Answer::DismissProposal).unwrap();
    assert_eq!(path, "/proposals/p1/dismiss");
    assert!(proposal_call(&id, &Answer::Approve).is_none());
}

#[test]
fn the_inbox_lists_proposals_with_task_and_project_names() {
    let inbox: ApiInbox = serde_json::from_str(
        r#"{"items": [], "proposals": [{
                "id": "p1", "project": "demo", "execution": "e1",
                "proposal": {"title": "Add charts", "description": "", "success_criteria": ["x"],
                             "proposed_by": "dev", "step": "impl"},
                "proposed_at": "2026-01-01T10:00:00Z",
                "task": "t1", "task_title": "Parent", "project_name": "Demo app"}]}"#,
    )
    .unwrap();
    let d = proposal_decision(&inbox.proposals[0], ts("2026-01-01T10:05:00Z"));
    assert_eq!(d.project_name, "Demo app");
    assert_eq!(d.task_title, "Parent");
    assert_eq!(d.minutes_ago, 5);
    assert!(matches!(d.body, DecisionBody::TaskProposal { .. }));
}
