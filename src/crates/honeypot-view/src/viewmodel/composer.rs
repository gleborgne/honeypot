//! Writing a message to an agent: attached images, hints, what can be sent.

use honeypot_client::*;

/// Images per message and bytes per image the service accepts.
pub const MAX_IMAGES: usize = 4;
pub const MAX_IMAGE_BYTES: usize = 5 * 1024 * 1024;

/// Adds an image to the message being written. On refusal, the i18n key of the reason.
pub fn attach_image(
    images: &mut Vec<ImageAttachment>,
    image: ImageAttachment,
) -> Result<(), &'static str> {
    if !matches!(
        image.media_type.as_str(),
        "image/png" | "image/jpeg" | "image/gif" | "image/webp"
    ) {
        return Err("ui.message.image_type");
    }
    if image.bytes.len() > MAX_IMAGE_BYTES {
        return Err("ui.message.image_too_large");
    }
    if images.len() >= MAX_IMAGES {
        return Err("ui.message.too_many_images");
    }
    images.push(image);
    Ok(())
}

/// Name of the `n`-th pasted image (1-based) of a message.
pub fn pasted_image_name(n: usize, media_type: &str) -> String {
    let ext = media_type.strip_prefix("image/").unwrap_or("png");
    let ext = if ext == "jpeg" { "jpg" } else { ext };
    format!("image-{n}.{ext}")
}

/// What to tell before sending, as an i18n key: the agent stopped, cannot see images, or will
/// read the message only at the end of its turn. `chat` sessions start on the first message.
pub fn message_hint(
    live: Option<&LiveSession>,
    chat: bool,
    has_images: bool,
) -> Option<&'static str> {
    match live {
        None if chat => None,
        None => Some("ui.message.not_running"),
        Some(live) if has_images && !live.accepts_images => Some("ui.message.no_images"),
        Some(live) if live.busy && live.queues_mid_turn => Some("ui.message.queued"),
        Some(_) => None,
    }
}

/// A message can go: text or at least one image.
pub fn can_send(text: &str, images: &[ImageAttachment]) -> bool {
    !text.trim().is_empty() || !images.is_empty()
}

#[cfg(test)]
mod tests;
