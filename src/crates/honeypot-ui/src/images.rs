//! Images of conversations: fetched once from the service, kept decoded-ready as GPUI images,
//! shown as thumbnails and, on click, larger.
//!
//! The service serves them at `.../attachments/<file>`; they never change, so they are kept for
//! the life of the window. A fetch runs on its own thread and never blocks the UI.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use gpui_kit::*;

use honeypot_client::{AttachmentSource, ServiceClient};

enum Slot {
    Loading,
    Ready(Arc<Image>),
    Failed,
}

/// What the screen can draw for an image right now.
pub enum Thumb {
    Loading,
    Ready(Arc<Image>),
    Failed,
}

/// The images fetched so far, by conversation and file.
pub struct Thumbs {
    client: Arc<dyn ServiceClient>,
    slots: Arc<Mutex<HashMap<(AttachmentSource, String), Slot>>>,
    /// Set when a fetch ended: the UI draws again.
    arrived: Arc<AtomicBool>,
}

impl Thumbs {
    pub fn new(client: Arc<dyn ServiceClient>) -> Self {
        Self {
            client,
            slots: Arc::default(),
            arrived: Arc::default(),
        }
    }

    fn slots(&self) -> MutexGuard<'_, HashMap<(AttachmentSource, String), Slot>> {
        self.slots.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// The image, starting its fetch the first time it is asked for.
    pub fn get(&self, source: &AttachmentSource, file: &str, media_type: &str) -> Thumb {
        let key = (source.clone(), file.to_owned());
        let mut slots = self.slots();
        match slots.get(&key) {
            Some(Slot::Ready(image)) => return Thumb::Ready(Arc::clone(image)),
            Some(Slot::Loading) => return Thumb::Loading,
            Some(Slot::Failed) => return Thumb::Failed,
            None => {}
        }
        slots.insert(key.clone(), Slot::Loading);
        drop(slots);
        let (client, slots, arrived) = (
            Arc::clone(&self.client),
            Arc::clone(&self.slots),
            Arc::clone(&self.arrived),
        );
        let format = format_of(media_type);
        std::thread::spawn(move || {
            let slot = match client.attachment(&key.0, &key.1) {
                Ok(bytes) => Slot::Ready(Arc::new(Image::from_bytes(format, bytes))),
                Err(_) => Slot::Failed,
            };
            slots
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .insert(key, slot);
            arrived.store(true, Ordering::Release);
        });
        Thumb::Loading
    }

    /// Drops a kept image (a task image deleted: its name may come back with other bytes).
    pub fn forget(&self, source: &AttachmentSource, file: &str) {
        self.slots().remove(&(source.clone(), file.to_owned()));
    }

    /// `true` once after images arrived.
    pub fn take_arrived(&self) -> bool {
        self.arrived.swap(false, Ordering::AcqRel)
    }
}

/// The GPUI format of a media type (the four the service accepts); PNG when unknown.
pub fn format_of(media_type: &str) -> ImageFormat {
    ImageFormat::from_mime_type(media_type).unwrap_or(ImageFormat::Png)
}

#[cfg(test)]
mod tests {
    // Not `super::*`: it would bring GPUI's own `test` macro over `#[test]`.
    use super::{AttachmentSource, Thumb, Thumbs, format_of};
    use gpui_kit::ImageFormat;
    use honeypot_client::mock::MockClient;
    use honeypot_core::ChatId;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    #[test]
    fn media_types_map_to_formats() {
        assert_eq!(format_of("image/png"), ImageFormat::Png);
        assert_eq!(format_of("image/jpeg"), ImageFormat::Jpeg);
        assert_eq!(format_of("image/webp"), ImageFormat::Webp);
        assert_eq!(format_of("image/gif"), ImageFormat::Gif);
        assert_eq!(format_of("what/ever"), ImageFormat::Png);
    }

    #[test]
    fn an_image_is_fetched_once_then_kept() {
        let thumbs = Thumbs::new(Arc::new(MockClient::new()));
        let source = AttachmentSource::Chat(ChatId::from("chat-quotas"));
        assert!(matches!(
            thumbs.get(&source, "a.png", "image/png"),
            Thumb::Loading
        ));
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Thumb::Ready(image) = thumbs.get(&source, "a.png", "image/png") {
                assert!(!image.bytes.is_empty());
                break;
            }
            assert!(Instant::now() < deadline, "the image never arrived");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(thumbs.take_arrived());
        assert!(!thumbs.take_arrived());
    }
}
