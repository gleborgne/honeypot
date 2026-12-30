//! Images of conversations: fetched once from the service, kept decoded-ready as GPUI images,
//! shown as thumbnails and, on click, larger.
//!
//! Recent images are shared across screens. Fetches never block the UI.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use gpui_kit::*;

use honeypot_client::{AttachmentSource, ServiceClient};

enum Slot {
    Loading(Arc<()>),
    Ready(Arc<Image>),
    /// Since when.
    Failed(Instant),
}

type Key = (AttachmentSource, String);
/// A refused image is asked for again after this: the file may have arrived since.
const RETRY_AFTER: Duration = Duration::from_secs(5);
const MAX_IMAGES: usize = 96;
const MAX_BYTES: usize = 32 * 1024 * 1024;

#[derive(Default)]
struct Slots {
    entries: HashMap<Key, (Instant, Slot)>,
    retry: Option<Instant>,
}

impl Slots {
    fn get(&mut self, key: &Key) -> Option<&Slot> {
        let (used, slot) = self.entries.get_mut(key)?;
        *used = Instant::now();
        Some(slot)
    }

    fn put(&mut self, key: Key, slot: Slot) {
        let now = Instant::now();
        self.entries.insert(key, (now, slot));
        self.trim(now);
    }

    fn trim(&mut self, now: Instant) {
        self.retry = None;
        loop {
            let bytes: usize = self
                .entries
                .values()
                .map(|(_, slot)| match slot {
                    Slot::Ready(image) => image.bytes.len(),
                    _ => 0,
                })
                .sum();
            if self.entries.len() <= MAX_IMAGES && bytes <= MAX_BYTES {
                break;
            }
            // Protect in-flight requests and the current burst of visible images.
            let oldest = self
                .entries
                .iter()
                .filter(|(_, (used, slot))| {
                    now.duration_since(*used) >= Duration::from_secs(2)
                        && !matches!(slot, Slot::Loading(_))
                })
                .min_by_key(|(_, (used, _))| *used)
                .map(|(key, _)| key.clone());
            let Some(oldest) = oldest else {
                self.retry = Some(now + Duration::from_secs(2));
                break;
            };
            self.entries.remove(&oldest);
        }
    }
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
    slots: Arc<Mutex<Slots>>,
    /// Counts the fetches that ended: the UI draws again.
    arrived: Arc<AtomicU64>,
    /// The ones this window drew.
    seen: AtomicU64,
}

impl Thumbs {
    pub fn new(client: Arc<dyn ServiceClient>) -> Self {
        Self {
            client,
            slots: Arc::default(),
            arrived: Arc::default(),
            seen: AtomicU64::default(),
        }
    }

    /// The same images for another window: none is fetched twice, and both hear of each one.
    pub fn shared(&self) -> Self {
        Self {
            client: Arc::clone(&self.client),
            slots: Arc::clone(&self.slots),
            arrived: Arc::clone(&self.arrived),
            seen: AtomicU64::new(self.arrived.load(Ordering::Acquire)),
        }
    }

    fn slots(&self) -> MutexGuard<'_, Slots> {
        self.slots.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// The image, starting its fetch the first time it is asked for.
    pub fn get(&self, source: &AttachmentSource, file: &str, media_type: &str) -> Thumb {
        let key = (source.clone(), file.to_owned());
        let mut slots = self.slots();
        match slots.get(&key) {
            Some(Slot::Ready(image)) => return Thumb::Ready(Arc::clone(image)),
            Some(Slot::Loading(_)) => return Thumb::Loading,
            Some(Slot::Failed(at)) if at.elapsed() < RETRY_AFTER => return Thumb::Failed,
            Some(Slot::Failed(_)) | None => {}
        }
        if slots
            .entries
            .values()
            .filter(|(_, slot)| matches!(slot, Slot::Loading(_)))
            .count()
            >= 8
        {
            return Thumb::Loading;
        }
        let ticket = Arc::new(());
        slots.put(key.clone(), Slot::Loading(ticket.clone()));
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
                Err(_) => Slot::Failed(Instant::now()),
            };
            let mut slots = slots.lock().unwrap_or_else(|p| p.into_inner());
            if matches!(slots.entries.get(&key), Some((_,Slot::Loading(current))) if Arc::ptr_eq(current,&ticket))
            {
                slots.put(key, slot);
            }
            arrived.fetch_add(1, Ordering::Release);
        });
        Thumb::Loading
    }

    /// Transfer the pasted preview after a successful upload, without fetching it again.
    pub fn remember(&self, source: AttachmentSource, file: String, image: Arc<Image>) {
        self.slots().put((source, file), Slot::Ready(image));
    }

    /// Drops a kept image (a task image deleted: its name may come back with other bytes).
    pub fn forget(&self, source: &AttachmentSource, file: &str) {
        self.slots()
            .entries
            .remove(&(source.clone(), file.to_owned()));
    }

    /// `true` once after images arrived.
    pub fn take_arrived(&self) -> bool {
        let mut slots = self.slots();
        if slots.retry.is_some_and(|at| Instant::now() >= at) {
            slots.trim(Instant::now());
        }
        let arrived = self.arrived.load(Ordering::Acquire);
        self.seen.swap(arrived, Ordering::Relaxed) != arrived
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
    fn old_images_are_released_without_evicting_a_pending_load() {
        let mut slots = super::Slots::default();
        let key = |n: usize| (AttachmentSource::Chat(ChatId::from("chat")), n.to_string());
        slots.put(key(0), super::Slot::Loading(Arc::new(())));
        let image = Arc::new(gpui_kit::Image::from_bytes(ImageFormat::Png, vec![1]));
        let weak = Arc::downgrade(&image);
        slots.put(key(1), super::Slot::Ready(image));
        for n in 2..=super::MAX_IMAGES {
            slots.put(key(n), super::Slot::Failed(Instant::now()));
        }
        assert!(weak.upgrade().is_some());
        slots.entries.get_mut(&key(1)).unwrap().0 -= Duration::from_secs(3);
        slots.trim(Instant::now());
        assert!(weak.upgrade().is_none());
        assert!(matches!(slots.get(&key(0)), Some(super::Slot::Loading(_))));
        assert_eq!(slots.entries.len(), super::MAX_IMAGES);
    }

    #[test]
    fn a_refused_image_is_asked_for_again_later() {
        let thumbs = Thumbs::new(Arc::new(MockClient::new()));
        let source = AttachmentSource::Chat(ChatId::from("chat-quotas"));
        let key = (source.clone(), "a.png".to_owned());
        let refused = |at| thumbs.slots().put(key.clone(), super::Slot::Failed(at));
        refused(Instant::now());
        let get = || thumbs.get(&source, "a.png", "image/png");
        assert!(matches!(get(), Thumb::Failed));
        refused(Instant::now().checked_sub(super::RETRY_AFTER).unwrap());
        assert!(matches!(get(), Thumb::Loading));
    }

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

    #[test]
    fn two_windows_share_the_images_and_both_hear_of_them() {
        let thumbs = Thumbs::new(Arc::new(MockClient::new()));
        let beside = thumbs.shared();
        let source = AttachmentSource::Chat(ChatId::from("chat-quotas"));
        thumbs.get(&source, "a.png", "image/png");
        let deadline = Instant::now() + Duration::from_secs(10);
        while !beside.take_arrived() {
            assert!(Instant::now() < deadline, "the image never arrived");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(thumbs.take_arrived(), "the other window did not take it");
        let there = beside.get(&source, "a.png", "image/png");
        assert!(matches!(there, Thumb::Ready(_)), "already fetched");
    }
}
