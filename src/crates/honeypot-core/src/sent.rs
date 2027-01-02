//! What the human wrote is done once. A client may choose the id of its message: the journal keeps
//! it with the message, or with the answer the message became, so the same id never does a second
//! thing, even after a restart.

use crate::{ExecutionEvent, TaskEvent};

/// An id a client may give to a message. It becomes the start of the file names of its pictures,
/// on disks that do not tell `A` from `a`.
pub fn is_message_id(id: &str) -> bool {
    let allowed = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    (16..=64).contains(&id.len()) && id.bytes().all(allowed)
}

/// A new id, for a message about to leave.
pub fn new_message_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

/// The id of the pictures of message `id`, when they go ahead of its text.
pub fn pictures_ahead(id: &str) -> String {
    format!("{id}-pictures")
}

/// The id of what was written, in the journal of a run or of a chat.
pub fn sent_in_run(event: &ExecutionEvent) -> Option<&str> {
    match event {
        ExecutionEvent::HumanMessage { id, .. } => Some(id),
        ExecutionEvent::HumanAnswered { message, .. } => message.as_deref(),
        _ => None,
    }
}

/// The same, in the journal of a task.
pub fn sent_in_task(event: &TaskEvent) -> Option<&str> {
    match event {
        TaskEvent::MessagePosted { id, .. } => Some(id),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_is_safe_in_a_file_name() {
        assert!(is_message_id(&new_message_id()));
        assert!(is_message_id("0123456789abcdef0123456789abcdef"));
        assert!(is_message_id("0198c5f0-aaaa-7000-8000-0123456789ab"));
        let long = "a".repeat(65);
        for id in [
            "",
            "short",
            "../0123456789abcdef",
            "0123456789ABCDEF",
            &long,
        ] {
            assert!(!is_message_id(id), "{id}");
        }
    }
}
