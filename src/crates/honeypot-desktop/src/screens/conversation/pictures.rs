//! The pictures of a conversation: a thumbnail, which a click shows large.

use std::sync::Arc;

use gpui_kit::*;

use crate::app::Shell;
use honeypot_client::AttachmentSource;
use honeypot_ui::components::focusable;
use honeypot_ui::i18n::tr;
use honeypot_ui::images::{Thumb, Thumbs};
use honeypot_ui::theme::{self, c};
use honeypot_view::viewmodel::ImageRef;

/// Side of a picture the human sent, or a tool gave back.
pub const SENT: f32 = 96.;
/// Side of a picture the agent made: it is the answer, so it shows larger.
pub const DRAWN: f32 = 220.;

/// A square thumbnail of an image; a click shows it large.
pub(super) fn thumbnail(
    id: impl Into<ElementId>,
    image: Arc<Image>,
    size: f32,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let large = Arc::clone(&image);
    focusable(div().id(id))
        .role(Role::Button)
        .aria_label(tr("ui.document.open.image"))
        .flex_none()
        .size(px(size))
        .overflow_hidden()
        .rounded(theme::radius_small())
        .border_1()
        .border_color(c(theme::BORDER))
        .cursor_pointer()
        .on_click(cx.listener(move |shell, _, _, cx| {
            shell.lightbox = Some(Arc::clone(&large));
            cx.notify();
        }))
        .child(
            img(image)
                .size_full()
                .rounded(theme::radius_small())
                .object_fit(ObjectFit::Cover),
        )
}

/// A stored image: its thumbnail once fetched, a placeholder while loading, its name if it
/// cannot be read.
pub fn stored_image(
    id: SharedString,
    source: &AttachmentSource,
    image: &ImageRef,
    size: f32,
    thumbs: &Thumbs,
    cx: &mut Context<Shell>,
) -> AnyElement {
    match thumbs.get(source, &image.file, &image.media_type) {
        Thumb::Ready(ready) => thumbnail(id, ready, size, cx).into_any_element(),
        Thumb::Loading | Thumb::Failed => div()
            .flex_none()
            .size(px(size))
            .flex()
            .items_center()
            .justify_center()
            .p_1()
            .rounded(theme::radius_small())
            .bg(c(theme::SURFACE_MUTED))
            .text_size(theme::text_meta())
            .text_color(c(theme::TEXT_SUBTLE))
            .overflow_hidden()
            .child(image.file.clone())
            .into_any_element(),
    }
}

/// Stored images side by side; `id` starts their names on the page.
pub fn stored_images(
    id: &str,
    source: &AttachmentSource,
    images: &[ImageRef],
    size: f32,
    thumbs: &Thumbs,
    cx: &mut Context<Shell>,
) -> Div {
    let shown = images.iter().enumerate().map(|(n, image)| {
        let id = SharedString::from(format!("{id}-{n}"));
        stored_image(id, source, image, size, thumbs, cx)
    });
    div().flex().flex_wrap().gap_2().children(shown)
}
