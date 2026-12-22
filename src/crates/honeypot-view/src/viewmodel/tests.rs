use super::*;
use honeypot_core::{ProjectId, TaskId};

fn stuck(id: &str, task: &str, rule: StallRule, details: StallDetails) -> Decision {
    Decision {
        body: DecisionBody::StuckAlert {
            rule,
            agent: Some("dev".into()),
            details,
        },
        id: id.into(),
        task: task.into(),
        ..question(task, 1)
    }
}

#[test]
fn each_stall_rule_reads_as_one_sentence_in_both_languages() {
    let say = |lang: &str, rule, details: &StallDetails| {
        stall_sentence_with(
            &|k, a| honeypot_i18n::translate_in(lang, k, a),
            rule,
            details,
        )
    };
    let minutes = StallDetails {
        minutes: Some(25),
        ..Default::default()
    };
    assert_eq!(
        say("fr", StallRule::NoProgress, &minutes),
        "Aucun progrès depuis 25 min"
    );
    assert_eq!(
        say("en", StallRule::NoProgress, &minutes),
        "No progress for 25 min"
    );
    let error = StallDetails {
        count: Some(4),
        error: Some("\n  test x failed\nsecond line".into()),
        ..Default::default()
    };
    assert_eq!(
        say("fr", StallRule::RepeatedError, &error),
        "Même erreur 4 fois : test x failed"
    );
    let long = StallDetails {
        count: Some(3),
        error: Some("e".repeat(300)),
        ..Default::default()
    };
    let sentence = say("en", StallRule::RepeatedError, &long);
    assert!(sentence.starts_with("Same error 3 times: eee"));
    assert!(sentence.ends_with('…') && sentence.chars().count() < 140);
    let turn = StallDetails {
        iteration: Some(3),
        max_iterations: Some(3),
        ..Default::default()
    };
    assert_eq!(
        say("fr", StallRule::LoopNearMax, &turn),
        "Dernier tour de boucle (3/3) sans approbation"
    );
    assert_eq!(
        say("en", StallRule::LoopNearMax, &turn),
        "Last loop turn (3/3) without approval"
    );
    // Details the service left out: a sentence without them, never a broken one.
    let none = StallDetails::default();
    assert_eq!(
        say("en", StallRule::NoProgress, &none),
        "No progress for a while"
    );
    assert_eq!(
        say("en", StallRule::LoopNearMax, &none),
        "Last loop turn without approval"
    );
}

#[test]
fn dismiss_is_the_only_choice_of_a_stuck_alert() {
    let alert = stuck("a", "t1", StallRule::NoProgress, StallDetails::default());
    assert_eq!(decision_kind(&alert), DecisionKind::Stuck);
    assert_eq!(decision_choices(&alert.body), vec![Choice::DismissAlert]);
}

#[test]
fn scheduled_dates_are_relative_and_human() {
    honeypot_i18n::set_locale("en");
    let tz = jiff::tz::TimeZone::UTC;
    let t = |s: &str| s.parse::<jiff::Timestamp>().unwrap();
    let now = t("2026-12-02T10:00:00Z"); // a Wednesday
    let when = |s: &str| relative_when(t(s), now, &tz);
    assert_eq!(when("2026-12-02T09:00:00Z"), "today 9:00");
    assert_eq!(when("2026-12-03T14:30:00Z"), "tomorrow 14:30");
    assert_eq!(when("2026-12-08T09:00:00Z"), "Tue Dec 8, 9:00");

    let fr = |key: &str, args: &[(&str, String)]| honeypot_i18n::translate_in("fr", key, args);
    let time = |h: &str| ("time", h.to_owned());
    assert_eq!(fr("ui.time.when.today", &[time("9 h")]), "aujourd'hui 9 h");
    assert_eq!(
        fr("ui.time.when.tomorrow", &[time("14 h 30")]),
        "demain 14 h 30"
    );
    let date = [
        ("weekday", fr("ui.time.weekday.1", &[])),
        ("day", "8".to_owned()),
        ("month", fr("ui.time.month.12", &[])),
        time("9 h"),
    ];
    assert_eq!(fr("ui.time.when.date", &date), "lun. 8 déc. 9 h");
    assert_eq!(fr("ui.time.clock_round", &[("h", "9".to_owned())]), "9 h");
}

#[test]
fn human_gate_kinds_go_through_the_catalog() {
    honeypot_i18n::set_locale("en");
    let gate = |detail: &str| StepView {
        id: "g".into(),
        kind: StepKind::HumanGate,
        state: StepState::Queued,
        detail: detail.into(),
        started_at: None,
        ended_at: None,
    };
    assert_eq!(step_meta(&gate("review")), "your turn \u{b7} review");
    assert_eq!(step_meta(&gate("signoff")), "your turn \u{b7} signoff");
    assert_eq!(step_meta(&gate("")), "your turn");
    assert_eq!(
        honeypot_i18n::translate_in("fr", "ui.step.gate.review", &[]),
        "relecture"
    );
}

#[test]
fn meta_lines_drop_empty_parts() {
    assert_eq!(join_meta(["honeypot", ""]), "honeypot");
    assert_eq!(join_meta(["a", " ", "b"]), "a \u{b7} b");
    assert_eq!(join_meta(Vec::<String>::new()), "");
}

fn card(id: &str, status: Option<ExecutionStatus>) -> TaskCard {
    TaskCard {
        id: TaskId::from(id),
        project: ProjectId::from("honeypot"),
        project_name: String::new(),
        title: format!("Task {id}"),
        orchestration: "feature-standard".into(),
        status,
        steps_total: 7,
        steps_done: 0,
        human_step: None,
        current_step: None,
        minutes: None,
        badges: vec![],
        ticket: None,
        depends_on: vec![],
        depends_on_title: None,
        activity: Default::default(),
    }
}

#[test]
fn running_executions_count_only_live_ones_of_the_project() {
    let mut other = card("z", Some(ExecutionStatus::Running));
    other.project = ProjectId::from("other");
    let tasks = vec![
        card("a", None),
        card("b", Some(ExecutionStatus::Running)),
        card("c", Some(ExecutionStatus::WaitingReview)),
        card("d", Some(ExecutionStatus::Paused)),
        card("e", Some(ExecutionStatus::Succeeded)),
        card("f", Some(ExecutionStatus::Interrupted)),
        card("g", Some(ExecutionStatus::Failed)),
        other,
    ];
    assert_eq!(running_executions(&tasks, &ProjectId::from("honeypot")), 3);
    assert_eq!(running_executions(&tasks, &ProjectId::from("other")), 1);
    assert_eq!(running_executions(&tasks, &ProjectId::from("none")), 0);
}

#[test]
fn step_visuals() {
    let step = |kind, state| StepView {
        id: "s".into(),
        kind,
        state,
        detail: String::new(),
        started_at: None,
        ended_at: None,
    };
    assert_eq!(
        step_visual(&step(StepKind::Agent, StepState::Succeeded)),
        StepVisual::Done
    );
    assert_eq!(
        step_visual(&step(StepKind::Supervised, StepState::Running)),
        StepVisual::Running
    );
    assert_eq!(
        step_visual(&step(StepKind::HumanGate, StepState::Queued)),
        StepVisual::Human
    );
    assert_eq!(
        step_visual(&step(StepKind::Action, StepState::Queued)),
        StepVisual::Todo
    );
    assert_eq!(
        step_visual(&step(StepKind::Agent, StepState::Failed)),
        StepVisual::Failed
    );
}

#[test]
fn the_action_bar_puts_the_likely_next_action_first() {
    use ExecutionStatus::*;
    assert_eq!(primary_action(Interrupted, 0), Some(PrimaryAction::Resume));
    assert_eq!(primary_action(PausedQuota, 0), Some(PrimaryAction::Resume));
    assert_eq!(primary_action(Paused, 2), Some(PrimaryAction::Resume));
    assert_eq!(
        primary_action(WaitingReview, 1),
        Some(PrimaryAction::OpenReview)
    );
    assert_eq!(
        primary_action(WaitingAnswer, 2),
        Some(PrimaryAction::Answer(2))
    );
    assert_eq!(primary_action(Running, 0), None);
    assert_eq!(primary_action(Failed, 0), Some(PrimaryAction::Relaunch));
    assert_eq!(primary_action(Succeeded, 0), Some(PrimaryAction::Relaunch));
    assert!(can_cancel_execution(Interrupted));
    assert!(!can_cancel_execution(Failed));
    assert!(can_cancel_step(Running));
    assert!(!can_cancel_step(Paused));
    assert!(can_edit_task(None));
    assert!(can_edit_task(Some(Failed)));
    assert!(!can_edit_task(Some(Running)));
}

#[test]
fn steps_say_who_works_on_them_and_why_they_wait() {
    let agent = |name: &str, model: Option<&str>, role| StepAgent {
        name: name.into(),
        harness: "claude".into(),
        model: model.map(Into::into),
        role,
    };
    let (main, calls) = step_agents_text(&[
        agent("sup", Some("opus"), AgentRole::Supervisor),
        agent("dev", None, AgentRole::SubAgent),
    ]);
    assert_eq!(main.as_deref(), Some("sup · claude · opus"));
    assert!(calls.unwrap().contains("dev"));
    assert_eq!(step_agents_text(&[]), (None, None));
    let text = queue_text(&QueuedStep {
        step: None,
        quota: "codex".into(),
        reason: QueueReason::HarnessLimit(3),
    });
    assert!(text.contains("codex") && text.contains('3'), "{text}");
    assert!(format_duration(130).contains('2'));
}

/// An open question of `task`, asked `minutes_ago`.
fn question(task: &str, minutes_ago: u32) -> Decision {
    Decision {
        id: format!("r-{task}-{minutes_ago}").into(),
        execution: "e".into(),
        task: task.into(),
        task_title: "T".into(),
        project: "honeypot".into(),
        project_name: "HoneyPot".into(),
        step: "s".into(),
        minutes_ago,
        body: DecisionBody::Question {
            text: String::new(),
            options: vec![],
        },
        overdue: false,
        concierge_until: None,
    }
}

#[test]
fn one_function_maps_a_state_to_its_family_and_color() {
    let state = |status, waits_slot| TaskState::of_status(Some(status), waits_slot);
    assert_eq!(TaskState::of_status(None, false), TaskState::Todo);
    // Queued, or running with every agent waiting for a harness slot: not running.
    let queued = state(ExecutionStatus::Queued, false);
    assert_eq!(queued, TaskState::WaitingSlot);
    let held = state(ExecutionStatus::Running, true);
    assert_eq!(held, TaskState::WaitingSlot);
    assert_eq!(TaskState::WaitingSlot.family(), StateFamily::Waiting);

    let running = state(ExecutionStatus::Running, false);
    assert_eq!(running, TaskState::Running);
    assert_eq!(running.family().color(), theme::RUNNING);

    let asked = state(ExecutionStatus::WaitingAnswer, false);
    assert_eq!(asked, TaskState::Answer);
    assert_eq!(asked.family().color(), theme::ACCENT);

    assert_eq!(StateFamily::Done.color(), theme::SUCCESS);
    assert_eq!(StateFamily::Waiting.color(), theme::TEXT_SUBTLE);
    assert_eq!(StateFamily::Problem.color(), theme::DANGER);
    assert_eq!(TaskState::Failed.family(), StateFamily::Problem);
    assert_eq!(TaskState::Interrupted.family(), StateFamily::Problem);
    // The status chips tell a queued execution from a running one.
    assert_ne!(
        status_colors(ExecutionStatus::Queued),
        status_colors(ExecutionStatus::Running)
    );
}

#[test]
fn log_rows_carry_the_ranges_to_color() {
    let entry = LogEntry {
        time: "14:03".into(),
        kind: LogKind::Write,
        text: "src/a.rs  +4 −1".into(),
        ..Default::default()
    };
    let row = log_row(&entry);
    assert_eq!(&row.text[row.time.clone()], "14:03");
    assert_eq!(row.text[row.kind.clone()].trim(), tr("ui.log.kind.write"));
    assert!(row.text.ends_with("src/a.rs  +4 −1"));
}

#[test]
fn copy_all_contains_every_entry_not_only_the_rendered_rows() {
    let entries: Vec<LogEntry> = (0..5000)
        .map(|i| LogEntry {
            time: "10:00".into(),
            kind: LogKind::Read,
            text: format!("file-{i}.rs"),
            ..Default::default()
        })
        .collect();
    let text = log_to_text(&entries);
    assert_eq!(text.lines().count(), 5000);
    assert!(text.lines().next().unwrap().ends_with("file-0.rs"));
    assert!(text.lines().last().unwrap().ends_with("file-4999.rs"));
}

#[test]
fn diff_flattening_and_totals() {
    let line = |kind| DiffLine {
        kind,
        old_no: None,
        new_no: None,
        text: "x".into(),
    };
    let diff = DiffData {
        files: vec![
            DiffFile {
                path: "a.rs".into(),
                added: 2,
                removed: 1,
                lines: vec![
                    line(DiffKind::Added),
                    line(DiffKind::Added),
                    line(DiffKind::Removed),
                ],
            },
            DiffFile {
                path: "b.rs".into(),
                added: 1,
                removed: 0,
                lines: vec![line(DiffKind::Added)],
            },
        ],
    };
    let flat = flatten_diff(&diff);
    assert_eq!(flat.len(), 6, "4 lines + 2 file headers");
    assert_eq!(flat[0].text, "a.rs");
    assert_eq!(
        diff_totals(&diff),
        DiffStats {
            files: 2,
            added: 3,
            removed: 1
        }
    );
}

#[test]
fn markdown_is_read_as_paragraphs_and_bullets() {
    let lines = markdown_lines("# Title\n\nA paragraph.\n\n- one\n- two\n");
    assert_eq!(
        lines,
        vec![
            MdLine {
                bullet: false,
                text: "Title".into()
            },
            MdLine {
                bullet: false,
                text: "A paragraph.".into()
            },
            MdLine {
                bullet: true,
                text: "one".into()
            },
            MdLine {
                bullet: true,
                text: "two".into()
            },
        ]
    );
}

#[test]
fn ages_use_the_right_unit() {
    honeypot_i18n::set_locale("en");
    assert_eq!(format_age(0), "just now");
    assert_eq!(format_age(5), "5 min ago");
    assert_eq!(format_age(120), "2 h ago");
    assert_eq!(format_age(3 * 1440), "3 d ago");
}

#[test]
fn step_times_and_lane_activity() {
    honeypot_i18n::set_locale("en");
    let t = |s: &str| s.parse::<jiff::Timestamp>().unwrap();
    let now = t("2026-12-02T10:00:00Z");
    assert_eq!(format_age_seconds(3), "just now");
    assert_eq!(format_age_seconds(12), "12 s ago");
    assert_eq!(format_age_seconds(300), "5 min ago");
    assert_eq!(format_span(40), "40 s");

    let mut step = StepView {
        id: "build".into(),
        kind: StepKind::Agent,
        state: StepState::Running,
        detail: String::new(),
        started_at: Some(t("2026-12-02T09:55:00Z")),
        ended_at: None,
    };
    assert_eq!(
        step_started_text(&step, now).as_deref(),
        Some("started 5 min ago")
    );
    assert_eq!(step_duration(&step), None);
    step.state = StepState::Succeeded;
    step.ended_at = Some(t("2026-12-02T09:59:00Z"));
    assert_eq!(step_started_text(&step, now), None);
    assert_eq!(step_duration(&step).as_deref(), Some("4 min"));

    let mut lane = LaneView {
        name: "dev-1".into(),
        harness: "codex".into(),
        blocks: Vec::new(),
        status: LaneStatus::Writing,
        last_activity: Some(t("2026-12-02T09:59:48Z")),
    };
    let recent = lane_activity(&lane, now).unwrap();
    assert_eq!(recent.text, "12 s ago");
    assert!(!recent.idle);
    // Working but silent for 7 min: idle.
    lane.last_activity = Some(t("2026-12-02T09:53:00Z"));
    let idle = lane_activity(&lane, now).unwrap();
    assert!(idle.idle);
    assert!(idle.text.contains("7 min"), "{}", idle.text);
    // Finished agents are silent on purpose.
    lane.status = LaneStatus::Finished;
    assert!(!lane_activity(&lane, now).unwrap().idle);
    lane.last_activity = None;
    assert_eq!(lane_activity(&lane, now), None);
}

fn at(seq: u64, item: TranscriptItem) -> TranscriptEntry {
    TranscriptEntry {
        seq,
        ts: "2026-05-01T10:00:00Z".parse().unwrap(),
        item,
    }
}

fn human(text: &str, images: usize, delivered: bool) -> TranscriptItem {
    TranscriptItem::HumanMessage {
        id: "m1".into(),
        text: text.into(),
        attachments: (0..images)
            .map(|n| honeypot_core::Attachment {
                id: format!("a{n}"),
                media_type: "image/png".into(),
                size: 3,
                file: format!("a{n}.png"),
            })
            .collect(),
        delivery: MessageDelivery::NextTurn,
        delivered,
        from: honeypot_core::Actor::Human,
    }
}

fn say(text: &str) -> TranscriptItem {
    TranscriptItem::AgentMessage { text: text.into() }
}

fn call(tool: &str, input: serde_json::Value) -> TranscriptItem {
    TranscriptItem::ToolCall {
        call_id: None,
        tool: tool.into(),
        input,
        output: None,
        is_error: false,
    }
}

#[test]
fn a_transcript_folds_into_bubbles() {
    let entries = [
        at(1, TranscriptItem::TurnCompleted),
        at(2, call("Read", serde_json::json!({ "file_path": "a.rs" }))),
        at(3, say("Reading done.")),
        at(4, say("  ")),
        at(5, call("Edit", serde_json::json!({ "file_path": "a.rs" }))),
        at(6, TranscriptItem::TurnCompleted),
        at(7, human("And the tests?", 2, false)),
        at(
            8,
            TranscriptItem::Permission {
                request: honeypot_core::RequestId::from("p1"),
                tool: "Bash".into(),
                input: serde_json::json!({ "command": "cargo test" }),
                decision: Some(honeypot_core::PermissionDecision::AllowOnce),
                answered_at: Some(jiff::Timestamp::UNIX_EPOCH),
            },
        ),
        at(9, say("Tests pass.")),
        at(
            10,
            TranscriptItem::Error {
                message: "quota".into(),
            },
        ),
    ];
    let bubbles = chat_messages(&entries);
    assert_eq!(
        bubbles,
        [
            ChatMessage::Agent {
                text: vec!["Reading done.".into()],
                tools: vec![ToolUse::Read("a.rs".into()), ToolUse::Write("a.rs".into())],
            },
            ChatMessage::User {
                text: "And the tests?".into(),
                images: vec![
                    ImageRef {
                        file: "a0.png".into(),
                        media_type: "image/png".into(),
                    },
                    ImageRef {
                        file: "a1.png".into(),
                        media_type: "image/png".into(),
                    },
                ],
                waiting: true,
            },
            ChatMessage::Permission {
                request: honeypot_core::RequestId::from("p1"),
                tool: ToolUse::Command("cargo test".into()),
                facts: permission_facts(
                    "Bash",
                    &serde_json::json!({ "command": "cargo test" }),
                    None
                ),
                decision: Some(true),
                answered_at: Some(jiff::Timestamp::UNIX_EPOCH),
            },
            ChatMessage::Agent {
                text: vec!["Tests pass.".into()],
                tools: vec![],
            },
            ChatMessage::Error("quota".into()),
        ]
    );
}

#[test]
fn tools_are_sorted_by_what_they_do() {
    let none = serde_json::Value::Null;
    assert!(matches!(tool_use("WebSearch", &none), ToolUse::Web(_)));
    assert!(matches!(tool_use("bash", &none), ToolUse::Command(_)));
    assert!(matches!(tool_use("Grep", &none), ToolUse::Read(_)));
    assert_eq!(
        tool_use("mcp__honeypot__ask", &none),
        ToolUse::Other {
            tool: "mcp__honeypot__ask".into(),
            detail: String::new()
        }
    );
    assert_eq!(
        tool_use_text(&ToolUse::Other {
            tool: "lint".into(),
            detail: "src".into()
        }),
        "lint · src"
    );
}

fn image(media_type: &str, size: usize) -> ImageAttachment {
    ImageAttachment {
        name: "x".into(),
        media_type: media_type.into(),
        bytes: vec![0; size],
    }
}

#[test]
fn harness_choices_come_from_the_scheduler() {
    let usage = |name: &str| HarnessUsage {
        name: name.into(),
        used: 0,
        total: 1,
    };
    assert_eq!(chat_harnesses(&[]), ["claude", "codex"]);
    assert_eq!(
        chat_harnesses(&[usage("codex/work"), usage("codex/perso"), usage("claude")]),
        ["codex", "claude"]
    );
}

#[test]
fn a_new_chat_falls_back_on_the_first_harness_without_a_chat_agent() {
    let harnesses = vec!["claude".to_owned(), "codex".to_owned()];
    // The `chat` agent decides.
    assert_eq!(
        new_chat(None, None, " ", true, &harnesses),
        NewChat::default()
    );
    // No `chat` agent: a harness is needed.
    assert_eq!(
        new_chat(None, None, "", false, &harnesses)
            .harness
            .as_deref(),
        Some("claude")
    );
    // A chosen agent brings its harness; a chosen harness and model win.
    assert_eq!(
        new_chat(Some("dev"), None, "", false, &harnesses),
        NewChat {
            agent: Some("dev".into()),
            ..NewChat::default()
        }
    );
    assert_eq!(
        new_chat(None, Some("codex"), " gpt-5 ", true, &harnesses),
        NewChat {
            agent: None,
            harness: Some("codex".into()),
            model: Some("gpt-5".into()),
        }
    );
}

#[test]
fn a_chat_session_is_running_waiting_or_stopped() {
    let live = |busy| LiveSession {
        busy,
        accepts_images: true,
        queues_mid_turn: false,
    };
    assert_eq!(chat_state(None, true).0, "ui.chats.state_stopped");
    assert_eq!(
        chat_state(Some(&live(true)), true).0,
        "ui.chats.state_running"
    );
    assert_eq!(
        chat_state(Some(&live(false)), true).0,
        "ui.chats.state_idle"
    );
}

#[test]
fn a_chat_that_never_ran_is_ready_not_stopped() {
    assert_eq!(chat_state(None, false).0, "ui.chats.state_ready");
}

fn file_call(seq: u64, tool: &str, path: &str, done: bool) -> TranscriptEntry {
    at(
        seq,
        TranscriptItem::ToolCall {
            call_id: None,
            tool: tool.into(),
            input: serde_json::json!({ "file_path": path }),
            output: done.then(|| serde_json::json!("ok")),
            is_error: false,
        },
    )
}

#[test]
fn paths_are_shown_with_one_separator_style_and_the_user_home_as_tilde() {
    assert_eq!(
        display_path(r"C:\Users\me\HoneyPot/projects\demo", Some(r"c:\Users\me")),
        "~/HoneyPot/projects/demo"
    );
    assert_eq!(display_path(r"\\?\C:\data\demo\", None), "C:/data/demo");
    assert_eq!(display_path("/srv/demo", Some("/home/me")), "/srv/demo");
    assert_eq!(display_path("/home/me", Some("/home/me")), "~");
}

#[test]
fn files_changed_by_a_chat_come_from_its_write_tool_calls() {
    let entries = [
        file_call(1, "Read", "C:/home/demo/plan-v1.md", true),
        file_call(2, "Write", r"C:\home\demo\notes/quotas.md", true),
        file_call(3, "Edit", "C:/home/demo/plan-v1.md", true),
        file_call(4, "Edit", "C:/home/demo/plan-v1.md", true),
        file_call(5, "Grep", "src", true),
    ];
    assert_eq!(
        chat_changed(&entries, "C:/home/demo"),
        vec![
            ("notes/quotas.md".to_owned(), FileChange::Created),
            ("plan-v1.md".to_owned(), FileChange::Modified),
        ]
    );
    assert!(chat_changed(&[], "C:/home/demo").is_empty());
}

#[test]
fn a_file_being_written_shows_only_during_a_turn() {
    let entries = [file_call(1, "Write", r"C:\home\plan.md", false)];
    assert_eq!(
        chat_writing(&entries, true).as_deref(),
        Some("C:/home/plan.md")
    );
    assert_eq!(chat_writing(&entries, false), None);
    let done = [file_call(1, "Write", "plan.md", true)];
    assert_eq!(chat_writing(&done, true), None);
}

#[test]
fn tool_chips_name_the_action_then_its_target() {
    let chip = |tool: &str, key: &str, v: &str| {
        tool_chip_text(&tool_use(tool, &serde_json::json!({ key: v })))
    };
    assert!(chip("Read", "file_path", "notes/a.md").ends_with(" · notes/a.md"));
    assert!(chip("Bash", "command", "ls").ends_with(" · ls"));
    assert!(chip("WebSearch", "query", "x").ends_with(" · x"));
}

#[test]
fn every_permission_profile_has_lines() {
    for profile in [
        PermissionProfile::ReadOnly,
        PermissionProfile::ReadPlusTools,
        PermissionProfile::WriteWorktree,
        PermissionProfile::WriteHome,
    ] {
        assert!(!permission_lines(profile).is_empty());
    }
}

#[test]
fn a_task_is_drafted_from_the_conversation() {
    let entries = [
        at(
            1,
            human(
                "\n  Add a dark theme to the settings\nwith a switch",
                0,
                true,
            ),
        ),
        at(2, say("Done: tokens and a switch.\nTests pass.")),
        at(3, human("Also the kanban", 1, true)),
        at(4, say("")),
    ];
    let draft = task_draft(&entries);
    assert_eq!(draft.title, "Add a dark theme to the settings");
    assert_eq!(
        draft.description,
        "Add a dark theme to the settings\nwith a switch\n\nAlso the kanban\n\n> Done: tokens and a switch.\n> Tests pass."
    );
    assert_eq!(task_draft(&[]), TaskDraft::default());
    let long = "x".repeat(100);
    let title = task_draft(&[at(1, human(&long, 0, true))]).title;
    assert_eq!(title.chars().count(), DRAFT_TITLE_CHARS + 1);
    assert!(title.ends_with('…'));
}

#[test]
fn images_follow_the_service_limits() {
    let mut images = Vec::new();
    assert_eq!(
        attach_image(&mut images, image("image/bmp", 3)),
        Err("ui.message.image_type")
    );
    assert_eq!(
        attach_image(&mut images, image("image/png", MAX_IMAGE_BYTES + 1)),
        Err("ui.message.image_too_large")
    );
    for _ in 0..MAX_IMAGES {
        assert_eq!(attach_image(&mut images, image("image/webp", 3)), Ok(()));
    }
    assert_eq!(
        attach_image(&mut images, image("image/png", 3)),
        Err("ui.message.too_many_images")
    );
    assert_eq!(images.len(), MAX_IMAGES);

    assert_eq!(image_media_type("Shot.JPEG"), Some("image/jpeg"));
    assert_eq!(image_media_type("notes.txt"), None);
    assert_eq!(image_media_type("no-extension"), None);
    assert_eq!(pasted_image_name(2, "image/jpeg"), "image-2.jpg");
    assert_eq!(pasted_image_name(1, "image/png"), "image-1.png");
    assert!(can_send("", &images));
    assert!(!can_send("  ", &[]));
}

#[test]
fn the_hint_tells_how_the_agent_will_read_the_message() {
    let live = |busy, accepts_images, queues_mid_turn| LiveSession {
        busy,
        accepts_images,
        queues_mid_turn,
    };
    assert_eq!(
        message_hint(None, false, false),
        Some("ui.message.not_running")
    );
    assert_eq!(
        message_hint(None, true, false),
        None,
        "a chat starts on send"
    );
    assert_eq!(
        message_hint(Some(&live(false, false, false)), false, true),
        Some("ui.message.no_images")
    );
    assert_eq!(
        message_hint(Some(&live(true, true, true)), false, false),
        Some("ui.message.queued")
    );
    assert_eq!(
        message_hint(Some(&live(true, true, false)), true, true),
        None
    );
}

fn permission_body() -> DecisionBody {
    DecisionBody::Permission {
        agent: "dev".into(),
        command: "Bash: ls".into(),
        reason: String::new(),
        tool: "Bash".into(),
        input: serde_json::json!({ "command": "ls" }),
    }
}

#[test]
fn choices_follow_the_card_order_and_answers_are_primary() {
    use crate::style::BtnKind;
    assert_eq!(
        decision_choices(&permission_body()),
        [
            Choice::AllowOnce,
            Choice::AllowProject,
            Choice::AllowAgent,
            Choice::Deny
        ]
    );
    let failure = DecisionBody::StepFailure {
        agent: None,
        error: "boom".into(),
    };
    assert_eq!(decision_choices(&failure)[0], Choice::FixIt);
    let question = DecisionBody::Question {
        text: "?".into(),
        options: vec!["a".into(), "b".into()],
    };
    assert_eq!(
        decision_choices(&question),
        [Choice::Option(0), Choice::Option(1), Choice::PauseTask]
    );
    // No answer is amber: the accent only marks "your turn".
    for choice in [
        Choice::AllowOnce,
        Choice::ApprovePlan,
        Choice::FixIt,
        Choice::OpenReview,
    ] {
        assert_eq!(choice_style(choice), BtnKind::Primary);
    }
    assert_eq!(choice_style(Choice::Retry), BtnKind::Secondary);
    assert_eq!(choice_style(Choice::Deny), BtnKind::Danger);
}

#[test]
fn permission_facts_say_what_and_where() {
    let facts = permission_facts(
        "Bash",
        &serde_json::json!({ "command": " npm test " }),
        Some("C:/work/tree"),
    );
    assert_eq!(facts.categories, [PermissionCategory::RunCommands]);
    assert_eq!(facts.target.as_deref(), Some("npm test"));
    assert_eq!(facts.workdir.as_deref(), Some("C:/work/tree"));
    assert!(!facts.irreversible && !facts.outside);
    assert_eq!(facts.rules, ["run_commands: [\"npm test\"]"]);

    let push = permission_facts(
        "Bash",
        &serde_json::json!({ "command": "git -C x push origin && rm -rf dist" }),
        None,
    );
    assert_eq!(
        push.categories,
        [
            PermissionCategory::RunCommands,
            PermissionCategory::GitPush,
            PermissionCategory::DeleteFiles
        ]
    );
    assert!(push.irreversible);

    let argv = permission_facts(
        "shell",
        &serde_json::json!({ "command": ["bash", "-lc", "git push"] }),
        None,
    );
    assert_eq!(argv.target.as_deref(), Some("git push"));
    assert!(argv.categories.contains(&PermissionCategory::GitPush));

    let inside = permission_facts(
        "Edit",
        &serde_json::json!({ "file_path": "C:\\work\\tree\\src\\a.rs" }),
        Some("C:/work/tree"),
    );
    assert!(!inside.outside);
    let outside = permission_facts(
        "Write",
        &serde_json::json!({ "file_path": "C:/Users/me/.ssh/config" }),
        Some("C:/work/tree"),
    );
    assert!(outside.outside);
    assert!(permission_facts("Edit", &serde_json::json!({ "file_path": "../x" }), None).outside);

    let web = permission_facts(
        "WebFetch",
        &serde_json::json!({ "url": "https://example.org" }),
        None,
    );
    assert_eq!(web.categories, [PermissionCategory::Network]);
    assert_eq!(web.rules, ["network: [\"https://example.org\"]"]);

    let unknown = permission_facts("mystery", &serde_json::json!({}), None);
    assert!(unknown.categories.is_empty());
    assert_eq!(unknown.rules, ["tools: [mystery]"]);
}

/// The desktop sorts a request the same way as the engine, so the rule it shows is the one
/// "Always" saves.
#[test]
fn permission_facts_match_the_engine() {
    use honeypot_permissions::{categorize, learned_rules};
    let cases = [
        ("Bash", serde_json::json!({ "command": "npm test" })),
        (
            "Bash",
            serde_json::json!({ "command": "git push origin main" }),
        ),
        ("Bash", serde_json::json!({ "command": "rm -rf target" })),
        ("Bash", serde_json::json!({ "command": "git rm a.txt" })),
        (
            "shell",
            serde_json::json!({ "command": ["bash", "-c", "ls -la"] }),
        ),
        (
            "shell",
            serde_json::json!({ "command": ["cargo", "build"] }),
        ),
        ("Edit", serde_json::json!({ "file_path": "src/a.rs" })),
        ("WebSearch", serde_json::json!({ "query": "gpui" })),
        ("WebFetch", serde_json::json!({})),
        ("mystery", serde_json::json!({})),
    ];
    for (tool, input) in cases {
        let ours = permission_facts(tool, &input, None);
        let engine = categorize(tool, &input);
        let names: Vec<&str> = engine.iter().map(|t| t.category.name()).collect();
        let mine: Vec<&str> = ours.categories.iter().map(|c| c.name()).collect();
        assert_eq!(mine, names, "{tool} {input}");
        assert_eq!(
            ours.target,
            engine.first().and_then(|t| t.subject.clone()),
            "{tool} {input}"
        );
        assert_eq!(
            learned_rules(tool, &input).len(),
            ours.categories.len(),
            "{tool} {input}"
        );
    }
}

#[test]
fn the_review_leads_with_what_the_reviewer_asks() {
    use crate::style::BtnKind;
    assert_eq!(
        review_buttons(true),
        [
            (ReviewButton::RequestChanges, BtnKind::Primary),
            (ReviewButton::ApproveAnyway, BtnKind::Secondary)
        ]
    );
    assert_eq!(
        review_buttons(false)[0],
        (ReviewButton::Approve, BtnKind::Primary)
    );
    assert_eq!(
        changes_message(&["Use UTC".into(), "  ".into(), " Add a test ".into()]),
        "- Use UTC\n- Add a test"
    );
}

#[test]
fn clock_time_is_hours_and_minutes() {
    let text = clock_time(jiff::Timestamp::UNIX_EPOCH);
    assert_eq!(text.len(), 5);
    assert_eq!(&text[2..3], ":");
}

// ------------------------------------------------------------ calm task screen

fn fact_entry(step: &str, agent: &str, kind: LogKind, fact: LogFact) -> LogEntry {
    LogEntry {
        time: "14:00".into(),
        kind,
        text: String::new(),
        step: Some(step.into()),
        agent: (!agent.is_empty()).then(|| agent.to_owned()),
        fact,
    }
}

fn calm_step(id: &str, state: StepState) -> StepView {
    StepView {
        id: id.into(),
        kind: StepKind::Agent,
        state,
        detail: String::new(),
        started_at: None,
        ended_at: None,
    }
}

fn calm_exec(status: ExecutionStatus) -> ExecutionView {
    ExecutionView {
        id: "e".into(),
        task: "t".into(),
        orchestration: "o".into(),
        status,
        mode: WorkMode::Worktree,
        branch: None,
        repos: vec![],
        minutes: 0,
        steps: vec![],
        current_step: 0,
        lanes: vec![],
        checkpoints: vec![],
        artifacts: vec![],
        next_decision: None,
        diff_stats: DiffStats::default(),
        reason: None,
        workdirs: vec![],
        status_minutes: None,
        step_agents: Default::default(),
        queue: vec![],
    }
}

#[test]
fn test_counts_read_cargo_pytest_and_jest() {
    assert_eq!(
        test_counts("test result: ok. 11 passed; 0 failed; 0 ignored"),
        Some((11, 0))
    );
    // Two cargo test binaries add up.
    assert_eq!(
        test_counts("test result: ok. 3 passed; 0 failed\ntest result: FAILED. 4 passed; 2 failed"),
        Some((7, 2))
    );
    assert_eq!(
        test_counts("===== 11 passed, 1 failed in 0.42s ====="),
        Some((11, 1))
    );
    assert_eq!(
        test_counts("Tests:       1 failed, 11 passed, 12 total"),
        Some((11, 1))
    );
    assert_eq!(test_counts("Compiling honeypot v0.1.0"), None);
    assert_eq!(test_counts("the build passed review"), None);
}

#[test]
fn activity_groups_facts_by_step_newest_step_first() {
    let steps = [
        calm_step("spec", StepState::Succeeded),
        calm_step("build", StepState::Running),
    ];
    let entries = vec![
        fact_entry("spec", "a", LogKind::Read, LogFact::None),
        fact_entry("spec", "", LogKind::Event, LogFact::StepSucceeded),
        fact_entry(
            "build",
            "dev",
            LogKind::Write,
            LogFact::Wrote("x.rs".into()),
        ),
        fact_entry(
            "build",
            "dev",
            LogKind::Write,
            LogFact::Wrote("x.rs".into()),
        ),
        fact_entry(
            "build",
            "dev",
            LogKind::Write,
            LogFact::Wrote("y.rs".into()),
        ),
        fact_entry(
            "build",
            "dev",
            LogKind::Command,
            LogFact::Ran("cargo test".into()),
        ),
        fact_entry(
            "build",
            "dev",
            LogKind::Command,
            LogFact::Tests {
                passed: 3,
                failed: 1,
            },
        ),
        fact_entry("build", "dev", LogKind::Command, LogFact::Error),
    ];
    let summary = activity_summary(&entries, &steps);
    let names: Vec<&str> = summary.iter().map(|s| s.step.as_str()).collect();
    assert_eq!(names, ["build", "spec"]);
    assert_eq!(summary[0].state, Some(StepState::Running));
    assert_eq!(summary[1].facts, [ActivityFact::StepSucceeded]);
    let build = &summary[0].facts;
    // Problems first, then the work; files are counted once.
    assert_eq!(
        build[0],
        ActivityFact::Tests {
            passed: 3,
            failed: 1
        }
    );
    assert!(build[0].is_problem());
    assert!(build.contains(&ActivityFact::Errors { n: 1 }));
    assert!(build.contains(&ActivityFact::Wrote {
        agent: "dev".into(),
        files: 2
    }));
    assert!(build.contains(&ActivityFact::Ran {
        agent: "dev".into(),
        n: 1
    }));
}

#[test]
fn activity_keeps_at_most_ten_facts_per_step() {
    let steps = [calm_step("build", StepState::Running)];
    let entries: Vec<LogEntry> = (0..30)
        .map(|i| {
            fact_entry(
                "build",
                &format!("agent-{i}"),
                LogKind::Write,
                LogFact::Wrote("x.rs".into()),
            )
        })
        .collect();
    let summary = activity_summary(&entries, &steps);
    assert_eq!(summary[0].facts.len(), ACTIVITY_MAX_FACTS);
    // A step with only reads says nothing: it is left out.
    let reads = vec![fact_entry("build", "a", LogKind::Read, LogFact::None)];
    assert!(activity_summary(&reads, &steps).is_empty());
}

#[test]
fn activity_facts_read_in_english() {
    honeypot_i18n::set_locale("en");
    let wrote = ActivityFact::Wrote {
        agent: "dev-1".into(),
        files: 3,
    };
    assert_eq!(wrote.text(), "dev-1 changed 3 files");
    assert_eq!(
        ActivityFact::Tests {
            passed: 11,
            failed: 0
        }
        .text(),
        "Tests green: 11 passed"
    );
    assert_eq!(ActivityFact::Errors { n: 1 }.text(), "1 error");
}

#[test]
fn log_filter_hides_reads_and_picks_kinds_and_text() {
    let line = |kind, agent: &str, text: &str, fact| LogEntry {
        kind,
        agent: Some(agent.into()),
        text: text.into(),
        fact,
        ..Default::default()
    };
    let entries = vec![
        line(LogKind::Read, "dev-1", "src/a.rs", LogFact::None),
        line(
            LogKind::Write,
            "dev-1",
            "src/a.rs  +1",
            LogFact::Wrote("src/a.rs".into()),
        ),
        line(
            LogKind::Command,
            "dev-2",
            "cargo test",
            LogFact::Ran("cargo test".into()),
        ),
        line(LogKind::Command, "dev-2", "error: boom", LogFact::Error),
        line(LogKind::Mcp, "supervisor", "list_artifacts", LogFact::None),
    ];
    let mut filter = LogFilter::default();
    // Reads hidden by default, everything else shown.
    assert_eq!(filter_log(&entries, &filter), [1, 2, 3, 4]);
    filter.show_reads = true;
    assert_eq!(filter_log(&entries, &filter), [0, 1, 2, 3, 4]);
    filter.show_reads = false;
    filter.errors = true;
    assert_eq!(filter_log(&entries, &filter), [3]);
    filter.writes = true;
    assert_eq!(filter_log(&entries, &filter), [1, 3]);
    let filter = LogFilter {
        search: "  DEV-2 ".into(),
        ..Default::default()
    };
    assert_eq!(filter_log(&entries, &filter), [2, 3]);
    let filter = LogFilter {
        search: "a.rs".into(),
        ..Default::default()
    };
    assert_eq!(filter_log(&entries, &filter), [1]);
}

#[test]
fn log_rows_carry_the_agent_column() {
    let entry = LogEntry {
        time: "14:03".into(),
        kind: LogKind::Command,
        text: "cargo test".into(),
        agent: Some("dev-2".into()),
        fact: LogFact::Error,
        ..Default::default()
    };
    let row = log_row(&entry);
    assert_eq!(&row.text[row.agent.clone()], "dev-2");
    assert_eq!(row.kind_color, theme::DANGER);
    assert!(row.text.ends_with(" cargo test"));
    let without = log_row(&LogEntry::default());
    assert!(without.agent.is_empty());
}

#[test]
fn idle_reason_says_why_no_agent_works() {
    honeypot_i18n::set_locale("en");
    assert_eq!(idle_reason(&calm_exec(ExecutionStatus::Running), 0), None);
    assert_eq!(idle_reason(&calm_exec(ExecutionStatus::Succeeded), 0), None);
    assert_eq!(
        idle_reason(&calm_exec(ExecutionStatus::Running), 2),
        Some(tr("ui.calm.idle.decision"))
    );
    assert_eq!(
        idle_reason(&calm_exec(ExecutionStatus::Paused), 0),
        Some(tr("ui.calm.idle.paused"))
    );
    assert_eq!(
        idle_reason(&calm_exec(ExecutionStatus::Interrupted), 0),
        Some(tr("ui.calm.idle.interrupted"))
    );
}

#[test]
fn rewind_counts_the_steps_and_files_it_undoes() {
    let mut started = calm_step("build", StepState::Succeeded);
    started.started_at = Some(jiff::Timestamp::UNIX_EPOCH);
    let steps = [
        calm_step("spec", StepState::Succeeded),
        started,
        calm_step("review", StepState::Running),
        calm_step("ship", StepState::Queued),
    ];
    let entries = vec![
        fact_entry(
            "spec",
            "a",
            LogKind::Write,
            LogFact::Wrote("plan.md".into()),
        ),
        fact_entry("build", "a", LogKind::Write, LogFact::Wrote("x.rs".into())),
        fact_entry("build", "b", LogKind::Write, LogFact::Wrote("x.rs".into())),
        fact_entry("review", "a", LogKind::Write, LogFact::Wrote("y.rs".into())),
    ];
    let before_build = CheckpointLabel::BeforeStep("build".into());
    assert_eq!(
        rewind_cost(&before_build, &steps, &entries),
        (Some(2), Some(2))
    );
    let after_spec = CheckpointLabel::AfterStep("spec".into());
    assert_eq!(
        rewind_cost(&after_spec, &steps, &entries),
        (Some(2), Some(2))
    );
    // Without steps on the log lines, the files cannot be known.
    let bare: Vec<LogEntry> = entries
        .iter()
        .cloned()
        .map(|e| LogEntry { step: None, ..e })
        .collect();
    assert_eq!(rewind_cost(&before_build, &steps, &bare), (Some(2), None));
    assert_eq!(
        rewind_cost(&CheckpointLabel::TestsGreen, &steps, &entries),
        (None, None)
    );
}

#[test]
fn rewind_text_leaves_out_what_is_unknown() {
    honeypot_i18n::set_locale("en");
    assert_eq!(
        rewind_text(Some(3), Some(7)),
        "Go back here · undoes 3 steps, 7 files"
    );
    assert_eq!(rewind_text(Some(1), None), "Go back here · undoes 1 step");
    assert_eq!(rewind_text(None, None), "Go back here");
    assert_eq!(rewind_text(Some(0), Some(0)), "Go back here");
    assert_eq!(rewind_undoes(None, Some(1)).as_deref(), Some("1 file"));
}

#[test]
fn resume_all_takes_the_stopped_executions() {
    let mut paused = card("a", Some(ExecutionStatus::Paused));
    paused.activity.execution = Some("e-a".into());
    let mut running = card("b", Some(ExecutionStatus::Running));
    running.activity.execution = Some("e-b".into());
    let mut quota = card("c", Some(ExecutionStatus::PausedQuota));
    quota.activity.execution = Some("e-c".into());
    let failed = card("d", Some(ExecutionStatus::Failed));
    let ids = resumable(&[&paused, &running, &quota, &failed]);
    assert_eq!(
        ids,
        [
            honeypot_core::ExecutionId::from("e-a"),
            honeypot_core::ExecutionId::from("e-c")
        ]
    );
}
