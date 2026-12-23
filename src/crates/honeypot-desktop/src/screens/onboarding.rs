//! What the app shows while the service is not running (spec §3, §4), and the first run.
//!
//! First run, in three steps with the current one visible on top:
//! 1. **Tools**: is Claude Code / Codex installed here (`harness_check`, no LLM call), with
//!    the command that installs a missing one and "Check again";
//! 2. **Root folder**: create one or use an existing one (`setup.rs`), then the service starts;
//! 3. **First project**: the project form of the settings screen; once a project exists, the
//!    **done** panel proposes the first task.
//!
//! Also the "connecting" panel and the "connection failed" panel, which names the cause when it
//! is known (port taken, service not found, token refused) and always offers "Retry".
//!
//! The work is in `setup.rs` (root folder), `service_process.rs` (the service) and
//! `harness_check.rs` (harnesses); this module only draws and forwards clicks.

use gpui_kit::component::input::InputState;
use gpui_kit::*;

use crate::app::Shell;
use crate::service_process::ServiceState;
use crate::setup::{self};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};

mod connection;
mod first_project;
mod header;
mod root_folder;
mod tools;

pub use connection::failure_text;
use connection::{connecting, failed};
pub use first_project::{harness_notice, render_ready};
pub use header::{minimal_header, service_chip_content};
use root_folder::welcome;
use tools::tools;

/// The steps of the first run, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    Tools,
    Root,
    Project,
    Done,
}

pub struct StartupState {
    new_path: Entity<InputState>,
    existing_path: Entity<InputState>,
    /// Reason the last "create" or "use" was refused, per card.
    new_error: Option<String>,
    existing_error: Option<String>,
    /// A failed start can lead back to the choice of the root folder.
    pub choosing: bool,
    /// The first root folder was just set: the project step, then the done panel, are shown
    /// until the user moves on.
    pub ready: bool,
    /// Where the first run is. Before the service runs: `Tools` or `Root`.
    pub step: Step,
}

impl StartupState {
    pub fn new(window: &mut Window, cx: &mut App) -> Self {
        let default = setup::default_new_root()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let new_path = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder(tr("ui.onboarding.path"));
            input.set_value(default, window, cx);
            input
        });
        let existing_path =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr("ui.onboarding.path")));
        Self {
            new_path,
            existing_path,
            new_error: None,
            existing_error: None,
            choosing: false,
            ready: false,
            step: Step::Tools,
        }
    }
}

fn page() -> Div {
    div()
        .flex()
        .flex_col()
        .gap_4()
        .w_full()
        .max_w(px(720.))
        .px_6()
        .py(px(48.))
}

fn scroll(id: &'static str, page: Div) -> AnyElement {
    div()
        .id(id)
        .size_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .child(page.flex_none())
        .into_any_element()
}

fn error_line(text: &str) -> Div {
    div()
        .px_3()
        .py_2()
        .rounded(theme::radius_small())
        .bg(c(theme::DANGER_BG))
        .border_1()
        .border_color(c(theme::DANGER_BORDER))
        .text_color(c(theme::DANGER))
        .text_size(theme::text_secondary())
        .child(text.to_owned())
}

fn mono_meta(text: impl Into<SharedString>) -> Div {
    div()
        .font_family(theme::mono())
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(text.into())
}

fn panel_title(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(theme::text_title())
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into())
}

/// The three steps on top of each first-run page; `current` is highlighted, the steps before it
/// carry a check.
fn stepper(current: Step) -> Div {
    let steps = [
        (Step::Tools, "ui.onboarding.step.tools"),
        (Step::Root, "ui.onboarding.step.root"),
        (Step::Project, "ui.onboarding.step.project"),
    ];
    let mut row = div().flex().flex_wrap().items_center().gap_2();
    for (i, (step, key)) in steps.into_iter().enumerate() {
        if i > 0 {
            row = row.child(div().w(px(28.)).h(px(1.)).bg(c(theme::BORDER_STRONG)));
        }
        let marker = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(22.))
            .rounded_full()
            .text_size(theme::text_meta())
            .font_weight(FontWeight::SEMIBOLD);
        let number = (i + 1).to_string();
        let (marker, label) = if step < current {
            (
                marker
                    .bg(c(theme::SUCCESS_BG))
                    .text_color(c(theme::SUCCESS))
                    .child(icon(AppIcon::Check, ICON_SMALL)),
                div().text_color(c(theme::TEXT_STRONG_MUTED)),
            )
        } else if step == current {
            (
                marker
                    .bg(c(theme::TEXT))
                    .text_color(c(theme::SURFACE))
                    .child(number),
                div()
                    .text_color(c(theme::TEXT))
                    .font_weight(FontWeight::SEMIBOLD),
            )
        } else {
            (
                marker
                    .border_1()
                    .border_color(c(theme::BORDER_STRONG))
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(number),
                div().text_color(c(theme::TEXT_SUBTLE)),
            )
        };
        row = row.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_size(theme::text_secondary())
                .child(marker)
                .child(label.child(tr(key))),
        );
    }
    row
}

/// The screen drawn instead of the route while the service is not running.
pub fn render_startup(shell: &mut Shell, cx: &mut Context<Shell>) -> AnyElement {
    match shell.service.state() {
        ServiceState::NeedsRoot if shell.startup.step == Step::Tools => tools(cx),
        ServiceState::NeedsRoot => welcome(shell, cx),
        _ if shell.startup.choosing => welcome(shell, cx),
        ServiceState::Failed(failure) => failed(shell, &failure, cx),
        ServiceState::Connecting | ServiceState::Running { .. } => connecting(),
    }
}
