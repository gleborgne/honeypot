use super::*;
use crate::viewmodel::*;

fn image(media_type: &str, size: usize) -> ImageAttachment {
    ImageAttachment {
        name: "x".into(),
        media_type: media_type.into(),
        bytes: vec![0; size],
    }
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
        signed_out: false,
        out_of_credit: false,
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
