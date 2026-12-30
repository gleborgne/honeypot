//! The header while the service is not running, the logo and the service chip.

use gpui_kit::*;

use super::{connecting_text, failed_text};
use crate::app::Shell;
use crate::service_process::ServiceState;
use crate::window_bar::{SLIM, bar};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::viewmodel::TagKind;

/// The header while the service is not running: the name and the service state only.
pub fn minimal_header(shell: &Shell) -> Div {
    let content = div()
        .flex()
        .items_center()
        .gap_3()
        .px_4()
        .child(logo())
        .child(div().flex_1())
        .child(service_chip_content(shell));
    div()
        .flex_none()
        .bg(c(theme::SURFACE))
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(bar(SLIM, content))
}

/// The app's mark and wordmark, as in the full header.
pub fn logo() -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .child(img(honeypot_ui::logo::header_logo()).size(px(24.)))
        .child(
            // "Pot" in the brand gold: a logo, the accent rule does not apply.
            div()
                .flex()
                .text_size(theme::text_heading())
                .font_weight(FontWeight::BOLD)
                .child("Honey")
                .child(div().text_color(c(theme::ACCENT)).child("Pot")),
        )
        .children(dev_tag())
}

/// The "DEV" tag beside the logo of a development build, nothing in the installed app.
pub fn dev_tag() -> Option<Stateful<Div>> {
    crate::identity::IS_DEV.then(|| {
        with_tooltip(
            tag(tr("ui.header.dev"), TagKind::Run)
                .font_weight(FontWeight::BOLD)
                .id("dev-tag"),
            tr("ui.header.dev_tip"),
        )
    })
}

/// Status dot and text of the service, with the root folder name once it runs.
pub fn service_chip_content(shell: &Shell) -> Div {
    let state = shell.service.state();
    let (color, text): (theme::Color, SharedString) = match &state {
        ServiceState::Running { .. } => {
            let name = shell.global.view.as_ref().and_then(|v| {
                v.active_root
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
            });
            (
                theme::SUCCESS,
                name.map(SharedString::from)
                    .unwrap_or_else(|| tr("ui.service.running")),
            )
        }
        ServiceState::Connecting => (theme::RUNNING, connecting_text(shell)),
        ServiceState::NeedsRoot => (theme::ACCENT, tr("ui.service.needs_root")),
        ServiceState::Failed(_) => (theme::DANGER, failed_text(shell)),
    };
    div()
        .flex()
        .items_center()
        .gap_1p5()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(status_dot(Some(color)))
        .child(text)
}
