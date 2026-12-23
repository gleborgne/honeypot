use super::*;

fn ts(s: &str) -> Timestamp {
    s.parse().unwrap()
}

#[test]
fn a_new_chat_sends_only_what_was_chosen() {
    assert_eq!(new_chat_body(&NewChat::default()), json!({}));
    let chosen = NewChat {
        agent: Some("dev".into()),
        harness: Some("codex".into()),
        model: Some("  gpt-5 ".into()),
    };
    assert_eq!(
        new_chat_body(&chosen),
        json!({"agent": "dev", "harness": "codex", "model": "gpt-5"})
    );
    let blank = NewChat {
        model: Some(" ".into()),
        ..NewChat::default()
    };
    assert_eq!(new_chat_body(&blank), json!({}));
}

#[test]
fn chats_are_named_by_their_harness_and_read_with_their_entries() {
    let now = ts("2026-05-01T10:30:00Z");
    let detail: ApiChatDetail = serde_json::from_value(json!({
        "id": "c1", "project": "demo", "harness": "claude", "model": "opus", "agent": "chat",
        "title": null, "created_at": "2026-05-01T10:00:00Z",
        "last_activity": "2026-05-01T10:20:00Z", "messages": 1, "live": null,
        "home": "C:/home/demo",
        "entries": [{ "seq": 1, "ts": "2026-05-01T10:20:00Z", "kind": "agent_message", "text": "Hi" }]
    }))
    .unwrap();
    let detail = chat_detail(detail, now);
    assert_eq!(detail.summary.title, "");
    assert_eq!(detail.summary.agent, "claude · opus");
    assert_eq!(detail.summary.agent_def, "chat");
    assert_eq!(detail.summary.minutes_ago, 10);
    assert_eq!(detail.home, "C:/home/demo");
    assert_eq!(detail.entries.len(), 1);
    assert_eq!(detail.live, None);
    assert_eq!(detail.conversation.model.as_deref(), Some("opus"));
    assert_eq!(harness_label("codex", None), "codex");
}

#[test]
fn a_chat_is_named_by_the_model_it_runs_now() {
    let named = |settings: serde_json::Value, live: serde_json::Value| {
        let chat: ApiChat = serde_json::from_value(json!({
            "id": "c1", "project": "demo", "harness": "claude", "model": "opus",
            "created_at": "2026-05-01T10:00:00Z", "last_activity": "2026-05-01T10:20:00Z",
            "settings": settings, "live": live
        }))
        .unwrap();
        chat_summary(&chat, ts("2026-05-01T10:30:00Z")).agent
    };
    assert_eq!(named(json!({}), json!(null)), "claude · opus");
    let haiku = json!({ "model": "haiku" });
    assert_eq!(named(haiku.clone(), json!(null)), "claude · haiku");
    assert_eq!(named(json!({}), haiku), "claude · haiku");
}
