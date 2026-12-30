use super::*;
use crate::viewmodel::*;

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
        ended_at: None,
        attachments: Vec::new(),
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
                images: vec![],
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
                message: "m1".into(),
            },
            ChatMessage::Permission {
                request: honeypot_core::RequestId::from("p1"),
                tool: ToolUse::Command("cargo test".into()),
                facts: Box::new(permission_facts(
                    "Bash",
                    &serde_json::json!({ "command": "cargo test" }),
                    None
                )),
                decision: Some(true),
                answered_at: Some(jiff::Timestamp::UNIX_EPOCH),
            },
            ChatMessage::Agent {
                text: vec!["Tests pass.".into()],
                tools: vec![],
                images: vec![],
            },
            ChatMessage::Error("quota".into()),
        ]
    );
}

#[test]
fn the_pictures_of_an_agent_are_in_its_bubble() {
    let file = |name: &str| honeypot_core::Attachment {
        id: name.into(),
        media_type: "image/jpeg".into(),
        size: 3,
        file: name.into(),
    };
    let mut drawn = call("generate_image", serde_json::json!({ "ImageName": "fox" }));
    if let TranscriptItem::ToolCall { attachments, .. } = &mut drawn {
        attachments.push(file("fox.jpg"));
    }
    let answered = TranscriptItem::AgentImages {
        attachments: vec![file("cat.jpg")],
    };
    let bubbles = chat_messages(&[at(1, drawn), at(2, say("Here.")), at(3, answered)]);
    let [ChatMessage::Agent { images, text, .. }] = &bubbles[..] else {
        panic!("{bubbles:?}");
    };
    assert_eq!(text, &["Here."]);
    let files: Vec<&str> = images.iter().map(|i| i.file.as_str()).collect();
    assert_eq!(files, ["fox.jpg", "cat.jpg"]);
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
    // Only an agent says which command `acp` starts.
    assert_eq!(chat_harnesses(&[usage("acp"), usage("pi")]), ["pi"]);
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
        ..LiveSession::default()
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
            ended_at: None,
            attachments: Vec::new(),
        },
    )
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
