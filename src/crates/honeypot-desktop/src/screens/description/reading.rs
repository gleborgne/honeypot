//! A text with its pictures, as it reads: the pictures are small and side by side, a click shows
//! one large.

use std::sync::Arc;

use gpui_kit::*;
use honeypot_core::{ProjectId, TaskId};

use super::files::{image_of, pictures};
use crate::app::Shell;
use honeypot_client::description::{self as model, Part};
use honeypot_ui::components::*;
use honeypot_ui::i18n::trf;
use honeypot_ui::images::Thumb;
use honeypot_ui::markdown_box;
use honeypot_ui::theme::{self, c};

/// A small picture: a screenshot is wide.
const WIDTH: f32 = 168.;
const HEIGHT: f32 = 105.;

/// `id` starts the names of what is drawn: two texts of a page have two.
pub fn reading(
    shell: &Shell,
    id: &str,
    project: &ProjectId,
    task: &TaskId,
    text: &str,
    cx: &mut Context<Shell>,
) -> Div {
    let mut page = div().flex().flex_col().gap_3().min_w_0();
    for (n, part) in model::parts(text).into_iter().enumerate() {
        let id = format!("{id}-{n}");
        page = match part {
            Part::Text(text) => {
                let blank = Arc::clone(&shell.description.blank);
                let inside = pictures(shell, project, task, &text);
                page.child(markdown_box::page(&id, &text, inside, Some(blank)))
            }
            Part::Pictures(files) => {
                let small = files
                    .iter()
                    .map(|file| small_picture(shell, &id, project, task, file, cx));
                page.child(div().flex().flex_wrap().gap_2().children(small))
            }
        };
    }
    page
}

fn small_picture(
    shell: &Shell,
    id: &str,
    project: &ProjectId,
    task: &TaskId,
    file: &str,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let label = trf("ui.description.open", &[("file", file.to_owned())]);
    let frame = div()
        .id(SharedString::from(format!("{id}-{file}")))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .w(px(WIDTH))
        .h(px(HEIGHT))
        .overflow_hidden()
        .rounded(theme::radius_small())
        .border_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE_MUTED))
        .role(Role::Button)
        .aria_label(label.clone());
    match image_of(shell, project, task, file) {
        Thumb::Ready(image) => {
            let large = Arc::clone(&image);
            let frame = focusable(frame.cursor_pointer().on_click(cx.listener(
                move |shell, _, _, cx| {
                    cx.stop_propagation();
                    shell.lightbox = Some(Arc::clone(&large));
                    cx.notify();
                },
            )));
            with_tooltip(frame, label).child(img(image).size_full().object_fit(ObjectFit::Cover))
        }
        Thumb::Loading => frame,
        Thumb::Failed => frame.child(icon_colored(
            AppIcon::ImageMissing,
            ICON,
            theme::TEXT_SUBTLE,
        )),
    }
}
