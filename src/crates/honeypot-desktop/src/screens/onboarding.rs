//! What the app shows while the service is not running (spec §3, §4): connecting, the first
//! launch (choose or create the root folder), a failed start with its reason; then, once the
//! first root folder is set, the "ready" panel.
//!
//! The work is in `setup.rs` (root folder) and `service_process.rs` (the service); this module
//! only draws and forwards clicks.

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::*;

use crate::app::{Route, Shell};
use crate::components::*;
use crate::i18n::{tr, trf};
use crate::service_process::{self, Failure, ServiceState};
use crate::setup::{self, SetupError};
use crate::theme::{self, c};

pub struct StartupState {
    new_path: Entity<InputState>,
    existing_path: Entity<InputState>,
    /// Reason the last "create" or "use" was refused, per card.
    new_error: Option<String>,
    existing_error: Option<String>,
    /// A failed start can lead back to the choice of the root folder.
    pub choosing: bool,
    /// The first root folder was just set: the "ready" panel is shown until the user moves on.
    pub ready: bool,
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
        }
    }
}

/// Which card a path goes to.
#[derive(Clone, Copy)]
enum Target {
    New,
    Existing,
}

/// The root folder is set: save it and start the service. In mock mode nothing is written.
fn use_root(shell: &mut Shell, target: Target, window: &mut Window, cx: &mut Context<Shell>) {
    let input = match target {
        Target::New => &shell.startup.new_path,
        Target::Existing => &shell.startup.existing_path,
    };
    let text = input.read(cx).value().to_string();
    let live = shell.service.is_live();
    // Checks only read the disk: the mock runs them too.
    let result = match target {
        Target::New if !live => Ok(None),
        Target::New => setup::create(&text).map(Some),
        Target::Existing => setup::check_existing(&text).map(|root| live.then_some(root)),
    }
    .map(|root| root.unwrap_or_default());
    let result = result.and_then(|root| {
        if !live {
            return Ok(());
        }
        match service_process::data_layout() {
            Some(layout) => setup::save_root(&layout, &root),
            None => Err(SetupError::Io(tr("ui.onboarding.error.no_data_dir").into())),
        }
    });
    let st = &mut shell.startup;
    match result {
        Ok(()) => {
            st.new_error = None;
            st.existing_error = None;
            st.choosing = false;
            st.ready = true;
            shell.service.start();
            shell.go(Route::Cockpit, window, cx);
        }
        Err(e) => {
            let message = Some(e.message());
            match target {
                Target::New => st.new_error = message,
                Target::Existing => st.existing_error = message,
            }
        }
    }
    cx.notify();
}

/// The system folder picker; the chosen folder fills the input of `target`.
fn browse(target: Target, window: &mut Window, cx: &mut Context<Shell>) {
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(tr("ui.onboarding.pick")),
    });
    cx.spawn_in(window, async move |this, cx| {
        let Ok(Ok(Some(paths))) = chosen.await else {
            return;
        };
        let Some(path) = paths.into_iter().next() else {
            return;
        };
        let _ = this.update_in(cx, |shell, window, cx| {
            let (input, path) = match target {
                Target::New => (&shell.startup.new_path, setup::new_root_in(&path)),
                Target::Existing => (&shell.startup.existing_path, path),
            };
            let text = path.display().to_string();
            input.update(cx, |input, cx| input.set_value(text, window, cx));
            cx.notify();
        });
    })
    .detach();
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
        .text_size(px(theme::TEXT_SECONDARY))
        .child(text.to_owned())
}

/// One of the two choices: a title, a line of help, the path, Browse and the main button.
fn choice_card(shell: &Shell, target: Target, cx: &mut Context<Shell>) -> Div {
    let (id, title, help, action, input, error, kind) = match target {
        Target::New => (
            "new",
            "ui.onboarding.create.title",
            "ui.onboarding.create.help",
            "ui.onboarding.create.action",
            &shell.startup.new_path,
            &shell.startup.new_error,
            BtnKind::Primary,
        ),
        Target::Existing => (
            "existing",
            "ui.onboarding.existing.title",
            "ui.onboarding.existing.help",
            "ui.onboarding.existing.action",
            &shell.startup.existing_path,
            &shell.startup.existing_error,
            BtnKind::Secondary,
        ),
    };
    let mut card = card()
        .p_5()
        .gap_3()
        .child(
            div()
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr(title)),
        )
        .child(muted(tr(help)))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .font_family(theme::MONO)
                        .child(Input::new(input)),
                )
                .child(
                    button(
                        SharedString::from(format!("onboarding-browse-{id}")),
                        tr("ui.onboarding.browse"),
                        BtnKind::Secondary,
                    )
                    .on_click(cx.listener(move |_, _, window, cx| browse(target, window, cx))),
                ),
        );
    if let Some(error) = error {
        card = card.child(error_line(error));
    }
    card.child(
        div().flex().child(
            button(
                SharedString::from(format!("onboarding-go-{id}")),
                tr(action),
                kind,
            )
            .on_click(cx.listener(move |shell, _, window, cx| use_root(shell, target, window, cx))),
        ),
    )
}

fn welcome(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
    let page = page()
        .child(page_title(tr("ui.onboarding.title")))
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(tr("ui.onboarding.intro1"))
                .child(tr("ui.onboarding.intro2")),
        )
        .child(choice_card(shell, Target::New, cx))
        .child(choice_card(shell, Target::Existing, cx));
    scroll("onboarding", page)
}

fn connecting() -> AnyElement {
    let page = page().items_center().child(
        card()
            .w_full()
            .p_6()
            .gap_2()
            .items_center()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(status_dot(Some(theme::RUNNING)))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr("ui.service.connecting")),
                    ),
            )
            .child(muted(tr("ui.service.connecting_help"))),
    );
    scroll("connecting", page)
}

/// `true` when the service output says its port is taken (`os error 10048` on Windows,
/// `EADDRINUSE` elsewhere): another program, or a service that is still starting.
pub fn port_in_use(failure: &Failure) -> bool {
    let Failure::Exited(output) = failure else {
        return false;
    };
    let output = output.to_lowercase();
    [
        "os error 10048",
        "os error 98)",
        "os error 48)",
        "address already in use",
        "address in use",
        "addrinuse",
    ]
    .iter()
    .any(|needle| output.contains(needle))
}

pub fn failure_text(failure: &Failure) -> String {
    let t = |key: &str, args: &[(&str, String)]| trf(key, args).to_string();
    match failure {
        _ if port_in_use(failure) => t("ui.service.failure.port_in_use", &[]),
        Failure::NoBinary => t("ui.service.failure.no_binary", &[]),
        Failure::Spawn(detail) => t("ui.service.failure.spawn", &[("detail", detail.clone())]),
        Failure::Exited(_) => t("ui.service.failure.exited", &[]),
        Failure::Timeout => t("ui.service.failure.timeout", &[]),
        Failure::Lost => t("ui.service.failure.lost", &[]),
        Failure::Remote(url) => t("ui.service.failure.remote", &[("url", url.clone())]),
        Failure::StopRefused => t("ui.service.failure.stop_refused", &[]),
    }
}

fn failed(failure: &Failure, url: Option<String>, cx: &mut Context<Shell>) -> AnyElement {
    let port_taken = port_in_use(failure);
    let mut panel = card()
        .w_full()
        .p_6()
        .gap_3()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(status_dot(Some(theme::DANGER)))
                .child(
                    div()
                        .text_size(px(18.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(tr("ui.service.failed")),
                ),
        )
        .child(div().child(failure_text(failure)));
    if port_taken {
        // The mock (and an app without a service address) has no URL to name.
        let help = match url {
            Some(url) => trf("ui.service.failure.port_in_use_help", &[("url", url)]),
            None => tr("ui.service.failure.port_in_use_help_local"),
        };
        panel = panel.child(muted(help));
    }
    if let Failure::Exited(output) = failure
        && !output.is_empty()
    {
        panel = panel
            .child(section_label(tr("ui.service.failure.output")))
            .child(mono_block(output.clone()));
    }
    let log = service_process::data_layout().map(|l| l.service_log());
    if let Some(log) = log.as_ref().filter(|l| l.is_file()) {
        panel = panel.child(muted(trf(
            "ui.service.log",
            &[("path", log.display().to_string())],
        )));
    }
    let mut actions = div().flex().gap_2().child(
        button(
            "service-retry",
            if port_taken {
                tr("ui.service.connect_existing")
            } else {
                tr("ui.service.retry")
            },
            BtnKind::Primary,
        )
        .on_click(cx.listener(|shell, _, _, cx| {
            shell.service.start();
            cx.notify();
        })),
    );
    if let Some(log) = log.filter(|l| l.is_file()) {
        actions = actions.child(
            button(
                "service-open-log",
                tr("ui.service.open_log"),
                BtnKind::Secondary,
            )
            .on_click(cx.listener(move |_, _, _, cx| cx.open_with_system(&log))),
        );
    }
    if !matches!(failure, Failure::Remote(_)) {
        actions = actions.child(
            button(
                "service-choose-root",
                tr("ui.service.choose_root"),
                BtnKind::Ghost,
            )
            .on_click(cx.listener(|shell, _, _, cx| {
                shell.startup.choosing = true;
                cx.notify();
            })),
        );
    }
    scroll("service-failed", page().child(panel.child(actions)))
}

/// The screen drawn instead of the route while the service is not running.
pub fn render_startup(shell: &mut Shell, cx: &mut Context<Shell>) -> AnyElement {
    match shell.service.state() {
        ServiceState::NeedsRoot => welcome(shell, cx),
        _ if shell.startup.choosing => welcome(shell, cx),
        ServiceState::Failed(failure) => failed(&failure, shell.service.url(), cx),
        ServiceState::Connecting | ServiceState::Running { .. } => connecting(),
    }
}

/// After the first root folder: where to go next.
pub fn render_ready(shell: &mut Shell, cx: &mut Context<Shell>) -> AnyElement {
    let root = shell
        .global
        .view
        .as_ref()
        .map(|v| v.active_root.display().to_string());
    let mut panel = card().w_full().p_6().gap_3().child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(status_dot(Some(theme::SUCCESS)))
            .child(
                div()
                    .text_size(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr("ui.onboarding.ready.title")),
            ),
    );
    if let Some(root) = root {
        panel = panel.child(
            div()
                .font_family(theme::MONO)
                .text_size(px(theme::TEXT_META))
                .text_color(c(theme::TEXT_SUBTLE))
                .child(root),
        );
    }
    panel = panel
        .child(
            div()
                .pt_2()
                .font_weight(FontWeight::MEDIUM)
                .child(tr("ui.onboarding.ready.empty")),
        )
        .child(muted(tr("ui.onboarding.ready.help")))
        .child(
            div()
                .flex()
                .gap_2()
                .child(
                    button(
                        "ready-first-project",
                        tr("ui.onboarding.ready.first_project"),
                        BtnKind::Primary,
                    )
                    .on_click(cx.listener(|shell, _, window, cx| {
                        shell.startup.ready = false;
                        super::settings::open_create(shell, window, cx);
                    })),
                )
                .child(
                    button(
                        "ready-tasks",
                        tr("ui.onboarding.ready.tasks"),
                        BtnKind::Secondary,
                    )
                    .on_click(cx.listener(|shell, _, window, cx| {
                        shell.startup.ready = false;
                        shell.go(Route::Cockpit, window, cx);
                    })),
                ),
        );
    scroll("ready", page().child(panel))
}

/// The header while the service is not running: the name and the service state only.
pub fn minimal_header(shell: &Shell) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_3()
        .h(px(52.))
        .px_4()
        .bg(c(theme::SURFACE))
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(logo())
        .child(div().flex_1())
        .child(service_chip_content(shell))
}

/// The app's mark and wordmark, as in the full header.
pub fn logo() -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .child(img(crate::logo::header_logo()).size(px(24.)))
        .child(
            // "Pot" in the brand gold: a logo, the accent rule does not apply.
            div()
                .flex()
                .text_size(px(16.))
                .font_weight(FontWeight::BOLD)
                .child("Honey")
                .child(div().text_color(c(theme::ACCENT)).child("Pot")),
        )
}

/// Status dot and text of the service, with the root folder name once it runs.
pub fn service_chip_content(shell: &Shell) -> Div {
    let state = shell.service.state();
    let (color, text): (u32, SharedString) = match &state {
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
        ServiceState::Connecting => (theme::RUNNING, tr("ui.service.connecting")),
        ServiceState::NeedsRoot => (theme::ACCENT, tr("ui.service.needs_root")),
        ServiceState::Failed(_) => (theme::DANGER, tr("ui.service.stopped")),
    };
    div()
        .flex()
        .items_center()
        .gap_1p5()
        .text_size(px(theme::TEXT_META))
        .text_color(c(theme::TEXT_SUBTLE))
        .child(status_dot(Some(color)))
        .child(text)
}

#[cfg(test)]
mod tests {
    use super::{Failure, port_in_use};

    #[test]
    fn port_in_use_is_recognised_from_the_service_output() {
        let exited = |s: &str| Failure::Exited(s.to_string());
        assert!(port_in_use(&exited(
            "Error: listening on 127.0.0.1:7420
  Une seule utilisation (os error 10048)"
        )));
        assert!(port_in_use(&exited("Address already in use (os error 98)")));
        assert!(!port_in_use(&exited("invalid root folder")));
        assert!(!port_in_use(&Failure::Timeout));
    }
}
