//! Human messages to agent sessions (§6 "Mode chat", §9): the rules a message must follow,
//! where its images go, and how a running session receives it.
//!
//! The pictures an agent makes, or gets from a tool, go to the same place.
//!
//! A message is journaled as [`honeypot_core::ExecutionEvent::HumanMessage`] (text and
//! attachment references); the image bytes are written to the `attachments/` folder next to
//! the journal, in the data folder, never in the journal itself.

use std::path::Path;

use honeypot_core::answered::DeviceRef;
use honeypot_core::{
    AccountRef, Actor, AnswerSource, Attachment, ContextUse, EventEnvelope, ExecutionEvent,
    HumanAnswer, MessageDelivery, SessionControls, SessionSettings, SourceKind,
};
use honeypot_harness::{IMAGE_MEDIA_TYPES, ImageInput, MidTurn, UserMessage, pictures};
use serde::{Deserialize, Serialize};

use crate::error::EngineError;
use crate::unread::Sent;

/// What the human reads when a harness would only allow `tool` for good.
pub(crate) fn only_for_good(tool: &str) -> String {
    honeypot_i18n::translate("engine.only_for_good", &[("tool", tool.to_owned())])
}

/// Largest image a message may carry, in bytes.
pub const MAX_IMAGE_BYTES: usize = 5 * 1024 * 1024;
/// Most images one message may carry.
pub const MAX_IMAGES: usize = 4;
/// Longest tool output kept in the journal, in bytes of JSON; longer ones are cut.
pub const MAX_TOOL_OUTPUT_BYTES: usize = 16 * 1024;

/// How a message of the human goes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sending {
    /// It waits for the end of the running turn, even when the harness could take it at once.
    pub hold: bool,
    /// Chosen by the client ([`honeypot_core::sent`]). One the journal knows already is not
    /// written again: the message goes to its agent, which never had it. The caller makes sure of
    /// that ([`waits`]).
    pub id: Option<String>,
}

impl From<bool> for Sending {
    fn from(hold: bool) -> Self {
        Self { hold, id: None }
    }
}

/// Who answers for the human: the phone it comes from, and the message that is the answer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AnswerOrigin {
    pub device: Option<DeviceRef>,
    pub message: Option<String>,
}

impl From<Option<DeviceRef>> for AnswerOrigin {
    fn from(device: Option<DeviceRef>) -> Self {
        Self {
            device,
            message: None,
        }
    }
}

/// Whether the journal says that `agent` never got the message `id`.
pub fn waits(events: &[EventEnvelope<ExecutionEvent>], agent: &str, id: &str) -> bool {
    Sent::of(events, agent).waits(id)
}

/// The same for the agent of a chat.
pub fn waits_in_chat(events: &[EventEnvelope<ExecutionEvent>], id: &str) -> bool {
    Sent::in_chat(events).waits(id)
}

/// What [`crate::Engine::send_message`] reports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SentMessage {
    /// Id of the journaled `HumanMessage`.
    pub id: String,
    pub delivery: MessageDelivery,
    pub attachments: Vec<Attachment>,
}

/// What a live harness session takes (set while the session runs).
#[derive(Debug, Clone, Copy)]
pub(crate) struct LiveSession {
    pub mid_turn: MidTurn,
    pub accepts_images: bool,
}

/// What a client needs to know to write to a live session, and to control it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionInfo {
    /// A turn is running.
    pub busy: bool,
    /// The harness takes images.
    pub accepts_images: bool,
    /// A message written during a turn waits for the turn end.
    pub queues_mid_turn: bool,
    pub controls: SessionControls,
    /// What the human chose for this agent.
    pub settings: SessionSettings,
    /// What the next turn runs with. `None`: the default of the harness.
    pub model: Option<String>,
    pub effort: Option<String>,
    pub context: ContextUse,
    /// It waits for the human to sign in to its harness again.
    pub signed_out: bool,
    /// The account of the harness it works under. `None`: the sign-in of the machine.
    pub account: Option<AccountRef>,
    /// Nothing is left of that account: it waits for credit, or for another account.
    pub out_of_credit: bool,
}

/// The text of a message as its agent reads it: a message of the concierge says so.
pub(crate) fn for_agent(by: &Actor, text: String) -> String {
    match by {
        Actor::Human | Actor::Agent(_) => text,
        Actor::Concierge => format!(
            "Message from the concierge of the task, which speaks for the user (they can read \
             it too):\n\n{text}"
        ),
    }
}

/// An answer as the agent that asked reads it.
pub(crate) fn answer_for_agent(
    by: &Actor,
    source: Option<&AnswerSource>,
    answer: HumanAnswer,
) -> HumanAnswer {
    match (answer, by) {
        (HumanAnswer::Reply { text }, Actor::Concierge) => {
            let origin = source.map_or_else(String::new, |s| {
                let place = match s.from {
                    SourceKind::Description => "the task".to_owned(),
                    SourceKind::Document => {
                        format!("the document `{}`", s.document.as_deref().unwrap_or("?"))
                    }
                    SourceKind::Human => "what the user wrote".to_owned(),
                };
                format!(", from {place}: \"{}\"", s.quote)
            });
            HumanAnswer::Reply {
                text: format!(
                    "{text}\n\n(Answered by the concierge of the task{origin}. The user can \
                     read this answer and may correct it.)"
                ),
            }
        }
        (answer, _) => answer,
    }
}

/// Checks a message against the limits (text or images, image count, size and type, and
/// whether the session takes images).
pub fn validate(message: &UserMessage, accepts_images: bool) -> Result<(), EngineError> {
    if message.text.trim().is_empty() && message.images.is_empty() {
        return Err(EngineError::EmptyMessage);
    }
    if message.images.len() > MAX_IMAGES {
        return Err(EngineError::TooManyImages {
            count: message.images.len(),
            max: MAX_IMAGES,
        });
    }
    for image in &message.images {
        if !IMAGE_MEDIA_TYPES.contains(&image.media_type.as_str()) {
            return Err(EngineError::ImageTypeUnsupported(image.media_type.clone()));
        }
        if image.data.len() > MAX_IMAGE_BYTES {
            return Err(EngineError::ImageTooLarge {
                size: image.data.len(),
                max: MAX_IMAGE_BYTES,
            });
        }
    }
    if !message.images.is_empty() && !accepts_images {
        return Err(EngineError::ImagesUnsupported);
    }
    Ok(())
}

/// A new message id (UUID v7: sortable by time).
pub fn new_message_id() -> String {
    uuid::Uuid::now_v7().simple().to_string()
}

fn extension(media_type: &str) -> &'static str {
    match media_type {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        _ => "bin",
    }
}

/// Media type of an attachment file name (for serving it back).
pub fn media_type_of(file: &str) -> Option<&'static str> {
    let ext = Path::new(file).extension()?.to_str()?.to_ascii_lowercase();
    let ext = if ext == "jpeg" { "jpg" } else { ext.as_str() };
    IMAGE_MEDIA_TYPES.into_iter().find(|t| extension(t) == ext)
}

/// Whether `file` is a plain attachment file name (no path separators, no `..`).
pub fn is_attachment_name(file: &str) -> bool {
    !file.is_empty()
        && file
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_'))
        && !file.starts_with('.')
        && !file.contains("..")
}

/// Writes the images of message `id` to `dir` (`<id>-<n>.<ext>`) and returns their
/// references.
pub fn store_attachments(
    dir: &Path,
    id: &str,
    images: &[ImageInput],
) -> Result<Vec<Attachment>, EngineError> {
    if images.is_empty() {
        return Ok(Vec::new());
    }
    std::fs::create_dir_all(dir).map_err(|e| EngineError::io(dir, e))?;
    images
        .iter()
        .enumerate()
        .map(|(n, image)| {
            let file = format!("{id}-{n}.{}", extension(&image.media_type));
            let path = dir.join(&file);
            std::fs::write(&path, &image.data).map_err(|e| EngineError::io(&path, e))?;
            Ok(Attachment {
                id: format!("{id}-{n}"),
                media_type: image.media_type.clone(),
                size: image.data.len() as u64,
                file,
            })
        })
        .collect()
}

/// The images of a journaled message, read again (those still there).
pub(crate) fn load_images(dir: &Path, attachments: &[Attachment]) -> Vec<ImageInput> {
    attachments
        .iter()
        .filter_map(|a| {
            Some(ImageInput {
                media_type: a.media_type.clone(),
                data: std::fs::read(dir.join(&a.file)).ok()?,
            })
        })
        .collect()
}

/// Writes what an agent drew, or got from a tool, to `dir`. A picture which cannot be written is
/// left out: the work of the agent goes on.
pub(crate) fn store_pictures(dir: &Path, images: &[ImageInput]) -> Vec<Attachment> {
    store_attachments(dir, &new_message_id(), images).unwrap_or_else(|error| {
        tracing::warn!(%error, "pictures of an agent are not kept");
        Vec::new()
    })
}

/// A tool result as kept in the journal: its text, and its pictures as files of `dir`.
pub(crate) fn journal_result(
    dir: &Path,
    mut output: serde_json::Value,
) -> (serde_json::Value, Vec<Attachment>) {
    let images = pictures::take(&mut output);
    (journal_output(output), store_pictures(dir, &images))
}

/// A tool output as kept in the journal: cut to [`MAX_TOOL_OUTPUT_BYTES`] of text.
pub fn journal_output(output: serde_json::Value) -> serde_json::Value {
    let text = match &output {
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    if text.len() <= MAX_TOOL_OUTPUT_BYTES {
        return output;
    }
    let mut cut = MAX_TOOL_OUTPUT_BYTES;
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    serde_json::Value::String(format!("{}\n[…]", &text[..cut]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(media_type: &str, size: usize) -> ImageInput {
        ImageInput {
            media_type: media_type.into(),
            data: vec![0; size],
        }
    }

    fn with(images: Vec<ImageInput>) -> UserMessage {
        UserMessage {
            text: "look".into(),
            images,
        }
    }

    #[test]
    fn limits() {
        assert!(validate(&UserMessage::text("hi"), false).is_ok());
        assert!(matches!(
            validate(&UserMessage::text("  "), true),
            Err(EngineError::EmptyMessage)
        ));
        assert!(validate(&with(vec![image("image/png", 10)]), true).is_ok());
        assert!(matches!(
            validate(&with(vec![image("image/bmp", 10)]), true),
            Err(EngineError::ImageTypeUnsupported(_))
        ));
        assert!(matches!(
            validate(&with(vec![image("image/png", MAX_IMAGE_BYTES + 1)]), true),
            Err(EngineError::ImageTooLarge { .. })
        ));
        assert!(matches!(
            validate(&with(vec![image("image/png", 1); MAX_IMAGES + 1]), true),
            Err(EngineError::TooManyImages { .. })
        ));
        assert!(matches!(
            validate(&with(vec![image("image/png", 1)]), false),
            Err(EngineError::ImagesUnsupported)
        ));
    }

    #[test]
    fn attachments_are_written_with_safe_names() {
        let dir = tempfile::tempdir().unwrap();
        let stored = store_attachments(
            dir.path(),
            "m1",
            &[image("image/png", 3), image("image/jpeg", 2)],
        )
        .unwrap();
        assert_eq!(stored[0].file, "m1-0.png");
        assert_eq!(stored[1].file, "m1-1.jpg");
        assert_eq!(std::fs::read(dir.path().join("m1-0.png")).unwrap().len(), 3);
        assert!(is_attachment_name("m1-0.png"));
        assert!(!is_attachment_name("../x.png"));
        assert!(!is_attachment_name("a/b.png"));
        assert_eq!(media_type_of("m1-1.jpg"), Some("image/jpeg"));
    }

    #[test]
    fn a_large_picture_of_a_tool_goes_to_a_file_whole() {
        let dir = tempfile::tempdir().unwrap();
        let mut data = b"\x89PNG\r\n\x1a\n".to_vec();
        data.resize(MAX_TOOL_OUTPUT_BYTES * 4, 7);
        let picture = ImageInput {
            media_type: "image/png".into(),
            data,
        };
        let output = serde_json::json!([{"type": "text", "text": "Done"},
            {"type": "image", "mimeType": "image/png", "data": picture.base64()}]);
        let (kept, files) = journal_result(dir.path(), output);
        assert_eq!(kept, serde_json::json!([{"type": "text", "text": "Done"}]));
        assert_eq!(files.len(), 1);
        let written = std::fs::read(dir.path().join(&files[0].file)).unwrap();
        assert_eq!(written, picture.data);
        assert!(is_attachment_name(&files[0].file));
        // A folder that cannot be made: the text stays.
        let blocked = dir.path().join(&files[0].file);
        assert!(store_pictures(&blocked, &[picture]).is_empty());
    }

    #[test]
    fn long_outputs_are_cut() {
        let long = serde_json::Value::String("é".repeat(MAX_TOOL_OUTPUT_BYTES));
        let cut = journal_output(long);
        assert!(cut.as_str().unwrap().len() <= MAX_TOOL_OUTPUT_BYTES + 8);
        let short = serde_json::json!({"a": 1});
        assert_eq!(journal_output(short.clone()), short);
    }
}
