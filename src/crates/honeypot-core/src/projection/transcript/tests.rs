use super::*;

fn transcript(events: &[EventEnvelope<ExecutionEvent>], agent: &str) -> Vec<TranscriptEntry> {
    let mut index = TranscriptIndex::default();
    let mut entries = Vec::new();
    for (i, event) in events.iter().enumerate() {
        index.extend(&mut entries, std::slice::from_ref(event), agent);
        assert_eq!(entries, super::transcript(&events[..=i], agent));
    }
    entries
}
use crate::projection::test_util::envelopes;

fn step() -> StepId {
    StepId::from("implement")
}

#[test]
fn a_background_command_is_one_entry_until_its_end() {
    let changed = |id: &str, status| {
        ExecutionEvent::BackgroundCommandChanged(BackgroundCommandChanged {
            step: step(),
            agent: "dev-1".into(),
            command: BackgroundCommand {
                id: id.into(),
                kind: Default::default(),
                description: "Runs the tests".into(),
                status,
            },
        })
    };
    let started = ExecutionEvent::AgentSessionStarted {
        step: step(),
        agent: "dev-1".into(),
        name: "dev".into(),
        harness: HarnessKind::Claude,
        model: None,
        account: None,
        handover: false,
    };
    let events = envelopes(vec![
        changed("old", BackgroundStatus::Running),
        started,
        changed("a", BackgroundStatus::Running),
        changed("a", BackgroundStatus::Done),
        // Told again by a harness that resumes, and the end of one nobody saw start.
        changed("a", BackgroundStatus::Stopped),
        changed("unknown", BackgroundStatus::Stopped),
        changed("b", BackgroundStatus::Running),
    ]);
    let shown: Vec<_> = transcript(&events, "dev-1")
        .into_iter()
        .filter_map(|e| match e.item {
            TranscriptItem::BackgroundCommand { command, ended_at } => {
                Some((command.id, command.status, ended_at))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        shown,
        [
            ("old".into(), BackgroundStatus::Stopped, Some(events[1].ts)),
            ("a".into(), BackgroundStatus::Done, Some(events[3].ts)),
            ("b".into(), BackgroundStatus::Running, None),
        ]
    );
}

#[test]
fn waiting_messages_change_until_they_are_delivered() {
    let sent = |id: &str, delivery| ExecutionEvent::HumanMessage {
        step: step(),
        agent: "dev-1".into(),
        id: id.into(),
        text: id.into(),
        attachments: Vec::new(),
        delivery,
        by: Actor::Human,
    };
    let events = envelopes(vec![
        sent("m1", MessageDelivery::NextTurn),
        sent("m2", MessageDelivery::NextTurn),
        sent("m3", MessageDelivery::Immediate),
        ExecutionEvent::HumanMessageRemoved {
            step: step(),
            agent: "dev-1".into(),
            message: "m1".into(),
        },
        ExecutionEvent::HumanMessageEdited {
            step: step(),
            agent: "dev-1".into(),
            message: "m2".into(),
            text: "better".into(),
        },
        ExecutionEvent::AgentTurnStopped {
            step: step(),
            agent: "dev-1".into(),
            waiting: vec!["m3".into()],
        },
    ]);
    let out = transcript(&events, "dev-1");
    assert_eq!(out.len(), 3);
    assert!(matches!(&out[0].item,
            TranscriptItem::HumanMessage { text, delivered: false, .. } if text == "better"));
    assert!(matches!(&out[1].item,
            TranscriptItem::HumanMessage { id, delivered: false, delivery: MessageDelivery::NextTurn, .. }
                if id == "m3"));
    assert_eq!(out[2].item, TranscriptItem::TurnStopped);
}

#[test]
fn a_message_sent_now_passes_before_the_ones_that_still_wait() {
    let sent = |id: &str| ExecutionEvent::HumanMessage {
        step: step(),
        agent: "dev-1".into(),
        id: id.into(),
        text: id.into(),
        attachments: Vec::new(),
        delivery: MessageDelivery::NextTurn,
        by: Actor::Human,
    };
    let read = |id: &str| ExecutionEvent::HumanMessageDelivered {
        step: step(),
        agent: "dev-1".into(),
        message: id.into(),
    };
    let says = |text: &str| ExecutionEvent::AgentMessage {
        step: step(),
        agent: "dev-1".into(),
        text: text.into(),
    };
    let over = || ExecutionEvent::AgentTurnCompleted {
        step: step(),
        agent: "dev-1".into(),
        usage: None,
    };
    let events = envelopes(vec![
        sent("m1"),
        sent("m2"),
        ExecutionEvent::AgentTurnStopped {
            step: step(),
            agent: "dev-1".into(),
            waiting: Vec::new(),
        },
        read("m2"),
        says("answer to m2"),
        over(),
        read("m1"),
        says("answer to m1"),
        over(),
    ]);
    let order: Vec<String> = transcript(&events, "dev-1")
        .into_iter()
        .filter_map(|e| match e.item {
            TranscriptItem::HumanMessage { text, .. } | TranscriptItem::AgentMessage { text } => {
                Some(text)
            }
            _ => None,
        })
        .collect();
    assert_eq!(order, ["m2", "answer to m2", "m1", "answer to m1"]);
}

#[test]
fn folds_one_agent_into_a_chat() {
    let events = envelopes(vec![
        ExecutionEvent::AgentSessionStarted {
            step: step(),
            agent: "dev-1".into(),
            name: "dev".into(),
            harness: HarnessKind::Fake,
            model: None,
            account: None,
            handover: false,
        },
        ExecutionEvent::AgentMessage {
            step: step(),
            agent: "other-1".into(),
            text: "not mine".into(),
        },
        ExecutionEvent::ToolCall {
            step: step(),
            agent: "dev-1".into(),
            tool: "Read".into(),
            input: serde_json::json!({"path": "a"}),
            call_id: Some("t1".into()),
        },
        ExecutionEvent::PermissionRequested {
            request: RequestId::from("p1"),
            step: step(),
            agent: "dev-1".into(),
            tool: "Bash".into(),
            input: serde_json::Value::Null,
        },
        ExecutionEvent::ToolResult {
            step: step(),
            agent: "dev-1".into(),
            call_id: "t1".into(),
            output: serde_json::json!("content"),
            is_error: false,
            attachments: vec![Attachment {
                id: "r1-0".into(),
                media_type: "image/png".into(),
                size: 3,
                file: "r1-0.png".into(),
            }],
        },
        ExecutionEvent::PermissionAnswered {
            request: RequestId::from("p1"),
            decision: PermissionDecision::AllowOnce,
            device: None,
        },
        ExecutionEvent::HumanMessage {
            step: step(),
            agent: "dev-1".into(),
            id: "m1".into(),
            text: "also add tests".into(),
            attachments: Vec::new(),
            delivery: MessageDelivery::NextTurn,
            by: Actor::Human,
        },
        ExecutionEvent::AgentTurnCompleted {
            step: step(),
            agent: "dev-1".into(),
            usage: None,
        },
        ExecutionEvent::HumanMessageDelivered {
            step: step(),
            agent: "dev-1".into(),
            message: "m1".into(),
        },
        ExecutionEvent::AgentMessage {
            step: step(),
            agent: "dev-1".into(),
            text: "Tests added.".into(),
        },
    ]);
    let items: Vec<TranscriptItem> = transcript(&events, "dev-1")
        .into_iter()
        .map(|e| e.item)
        .collect();
    assert_eq!(items.len(), 6);
    assert!(
        matches!(&items[1], TranscriptItem::ToolCall { output: Some(o), ended_at: Some(at), attachments, .. }
                if o == "content" && *at == events[4].ts && attachments[0].file == "r1-0.png")
    );
    assert!(matches!(
        &items[2],
        TranscriptItem::Permission {
            decision: Some(PermissionDecision::AllowOnce),
            answered_at: Some(at),
            ..
        } if *at == events[5].ts
    ));
    assert_eq!(items[3], TranscriptItem::TurnCompleted);
    assert!(matches!(
        &items[4],
        TranscriptItem::HumanMessage {
            delivered: true,
            delivery: MessageDelivery::NextTurn,
            ..
        }
    ));

    let sessions = sessions(&events);
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].agent, "dev-1");
    assert_eq!(sessions[0].messages, 2);
}
