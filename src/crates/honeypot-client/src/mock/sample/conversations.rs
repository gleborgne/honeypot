//! The demo conversations, chats and image.

use super::*;
use crate::mock::conversation_calls::conversation;
use honeypot_core::{ChatId, RequestId, SessionSettings};

/// A transcript entry of the demo (sequence numbers follow the vector).
pub(in crate::mock) fn entry(entries: &[TranscriptEntry], item: TranscriptItem) -> TranscriptEntry {
    TranscriptEntry {
        seq: entries.len() as u64 + 1,
        ts: jiff::Timestamp::now(),
        item,
    }
}

pub(in crate::mock) fn say(entries: &mut Vec<TranscriptEntry>, item: TranscriptItem) {
    let e = entry(entries, item);
    entries.push(e);
}

pub(in crate::mock) fn tool(
    entries: &mut Vec<TranscriptEntry>,
    tool: &str,
    input: serde_json::Value,
) {
    say(
        entries,
        TranscriptItem::ToolCall {
            call_id: None,
            tool: tool.into(),
            input,
            output: None,
            is_error: false,
            ended_at: None,
            attachments: Vec::new(),
        },
    );
}

/// A tool call which gives a picture back.
fn drawing(entries: &mut Vec<TranscriptEntry>, file: &str) {
    say(
        entries,
        TranscriptItem::ToolCall {
            call_id: None,
            tool: "Image generation".into(),
            input: serde_json::Value::Null,
            output: Some(serde_json::json!([])),
            is_error: false,
            ended_at: None,
            attachments: vec![honeypot_core::Attachment {
                id: file.into(),
                media_type: "image/png".into(),
                size: 0,
                file: file.into(),
            }],
        },
    );
}

/// The human writes, the fake agent answers and ends its turn.
pub(in crate::mock) fn converse(
    entries: &mut Vec<TranscriptEntry>,
    message: &OutgoingMessage,
    answer: &str,
) {
    let id = (message.id.clone()).unwrap_or_else(|| format!("m{}", entries.len() + 1));
    let attachments = message
        .images
        .iter()
        .enumerate()
        .map(|(n, image)| honeypot_core::Attachment {
            id: format!("{id}-{n}"),
            media_type: image.media_type.clone(),
            size: image.bytes.len() as u64,
            file: image.name.clone(),
        })
        .collect();
    say(
        entries,
        TranscriptItem::HumanMessage {
            id,
            text: message.text.clone(),
            attachments,
            delivery: MessageDelivery::Immediate,
            delivered: true,
            from: honeypot_core::Actor::Human,
        },
    );
    say(
        entries,
        TranscriptItem::AgentMessage {
            text: answer.into(),
        },
    );
    say(entries, TranscriptItem::TurnCompleted);
}

pub(in crate::mock) fn human(entries: &mut Vec<TranscriptEntry>, text: &str) {
    human_with_images(entries, text, &[]);
}

/// A human message with images; the demo serves [`sample_png`] for any image file.
fn human_with_images(entries: &mut Vec<TranscriptEntry>, text: &str, files: &[&str]) {
    let id = format!("m{}", entries.len() + 1);
    let attachments = files
        .iter()
        .enumerate()
        .map(|(n, file)| honeypot_core::Attachment {
            id: format!("{id}-{n}"),
            media_type: "image/png".into(),
            size: 0,
            file: (*file).into(),
        })
        .collect();
    say(
        entries,
        TranscriptItem::HumanMessage {
            id,
            text: text.into(),
            attachments,
            delivery: MessageDelivery::Immediate,
            delivered: true,
            from: honeypot_core::Actor::Human,
        },
    );
}

/// A 96x64 gradient PNG, written by hand (stored deflate blocks), for the demo thumbnails.
pub(in crate::mock) fn sample_png() -> Vec<u8> {
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = !0u32;
        for byte in bytes {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend((data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend(data);
        out.extend(&body);
        out.extend(crc32(&body).to_be_bytes());
    }
    const W: usize = 96;
    const H: usize = 64;
    let mut raw = Vec::new();
    for y in 0..H {
        raw.push(0); // filter: none
        for x in 0..W {
            raw.extend([(x * 255 / W) as u8, (y * 255 / H) as u8, 160]);
        }
    }
    // zlib stream: header, stored blocks of at most 65535 bytes, Adler-32.
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (n, block) in blocks.iter().enumerate() {
        z.push(u8::from(n + 1 == blocks.len()));
        z.extend((block.len() as u16).to_le_bytes());
        z.extend((!(block.len() as u16)).to_le_bytes());
        z.extend(*block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for byte in &raw {
        a = (a + u32::from(*byte)) % 65521;
        b = (b + a) % 65521;
    }
    z.extend(((b << 16) | a).to_be_bytes());
    let mut header = Vec::new();
    header.extend((W as u32).to_be_bytes());
    header.extend((H as u32).to_be_bytes());
    header.extend([8, 2, 0, 0, 0]); // 8 bits, RGB
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    chunk(&mut png, b"IHDR", &header);
    chunk(&mut png, b"IDAT", &z);
    chunk(&mut png, b"IEND", &[]);
    png
}

pub(in crate::mock) fn sample_agent_chats() -> Vec<(String, Vec<TranscriptEntry>)> {
    let mut dev = Vec::new();
    tool(
        &mut dev,
        "Read",
        serde_json::json!({ "file_path": "src/theme/tokens.ts" }),
    );
    say(
        &mut dev,
        TranscriptItem::AgentMessage {
            text: "Je remplace les couleurs codées en dur par les jetons du thème.".into(),
        },
    );
    tool(
        &mut dev,
        "Edit",
        serde_json::json!({ "file_path": "src/pages/Attendees.tsx" }),
    );
    vec![
        ("superviseur".into(), Vec::new()),
        ("dev-1".into(), dev),
        ("dev-2".into(), Vec::new()),
    ]
}

pub(in crate::mock) fn sample_chats() -> Vec<ChatDetail> {
    let summary = |id: &str, title: &str, agent: &str, minutes_ago| ChatSummary {
        id: ChatId::from(id),
        title: title.into(),
        agent: agent.into(),
        agent_def: "chat".into(),
        minutes_ago,
    };
    let empty = |s: ChatSummary| ChatDetail {
        summary: s,
        entries: Vec::new(),
        live: None,
        waiting: Vec::new(),
        conversation: conversation("claude", Some("sonnet"), SessionSettings::default()),
        writing: None,
        home: "~/HoneyPot/projects/honeypot".into(),
        changed: Vec::new(),
    };
    vec![
        ChatDetail {
            summary: summary(
                "chat-quotas",
                "Comment marchent les quotas Codex ?",
                "claude · sonnet",
                0,
            ),
            entries: {
                let mut e = Vec::new();
                human_with_images(
                    &mut e,
                    "Regarde comment Codex compte ses limites d'usage. On peut les lire avant de lancer un agent ?",
                    &["capture-quotas.png"],
                );
                tool(
                    &mut e,
                    "Read",
                    serde_json::json!({ "file_path": "notes/codex-acp.md" }),
                );
                say(
                    &mut e,
                    TranscriptItem::Permission {
                        request: RequestId::from("chat-perm-0"),
                        tool: "Bash".into(),
                        input: serde_json::json!({ "command": "codex --help" }),
                        decision: Some(honeypot_core::PermissionDecision::AllowOnce),
                        answered_at: Some(mock_ago(4 * 60)),
                    },
                );
                tool(
                    &mut e,
                    "Bash",
                    serde_json::json!({ "command": "codex --help" }),
                );
                tool(
                    &mut e,
                    "WebSearch",
                    serde_json::json!({ "query": "docs Codex" }),
                );
                drawing(&mut e, "schema-quotas.png");
                say(&mut e, TranscriptItem::AgentMessage { text: "Oui, en partie. Codex renvoie ses limites dans chaque réponse du protocole ACP (le protocole standard qui relie un éditeur à un agent).".into() });
                say(&mut e, TranscriptItem::AgentMessage { text: "HoneyPot peut donc lire le quota restant après le premier appel. Il ne peut pas le lire avant. J'ai noté les détails dans notes/quotas.md, dans le dossier maison.".into() });
                say(&mut e, TranscriptItem::TurnCompleted);
                human(&mut e, "Parfait. Ajoute un point au plan de l'étape 5.");
                say(
                    &mut e,
                    TranscriptItem::Permission {
                        request: RequestId::from("chat-perm-1"),
                        tool: "Edit".into(),
                        input: serde_json::json!({ "file_path": "plan-v1.md" }),
                        decision: None,
                        answered_at: None,
                    },
                );
                e
            },
            live: Some(LiveSession {
                busy: true,
                accepts_images: true,
                ..LiveSession::default()
            }),
            waiting: vec![RequestId::from("chat-perm-1")],
            conversation: conversation("claude", Some("sonnet"), SessionSettings::default()),
            writing: Some("plan-v1.md".into()),
            home: "~/HoneyPot/projects/honeypot".into(),
            changed: vec![
                ("notes/quotas.md".into(), FileChange::Created),
                ("plan-v1.md".into(), FileChange::Modified),
            ],
        },
        empty(summary(
            "chat-mobile",
            "Idées pour le mode mobile",
            "claude · sonnet",
            24 * 60,
        )),
        empty(summary(
            "chat-gpui",
            "Comparer GPUI et Tauri",
            "codex · gpt-5",
            3 * 24 * 60,
        )),
        empty(summary(
            "chat-spec",
            "Relire la spec v0.4",
            "claude · opus",
            4 * 24 * 60,
        )),
    ]
}
