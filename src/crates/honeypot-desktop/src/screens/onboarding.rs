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

use std::time::Duration;

use gpui_kit::component::Icon;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::*;

use crate::app::{Route, Shell};
use crate::harness_check;
use crate::service_process::{self, Cause, Failure, ServiceState};
use crate::setup::{self, SetupError};
use honeypot_client::HarnessHealth;
use honeypot_client::http::DEFAULT_PORT;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};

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
            st.step = Step::Project;
            shell.service.start();
            shell.go(Route::Board, window, cx);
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

/// Checks the harnesses again and redraws when the answer is there.
fn check_again(window: &mut Window, cx: &mut Context<Shell>) {
    harness_check::recheck();
    cx.notify();
    cx.spawn_in(window, async move |this, cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(200))
                .await;
            let checking = harness_check::checking();
            if this.update(cx, |_, cx| cx.notify()).is_err() || !checking {
                break;
            }
        }
    })
    .detach();
}

/// Opens the project form of the settings screen, then comes back to the done panel once the
/// first project exists. Leaving the settings screen without a project ends the first run.
fn create_first_project(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let before = shell.project.clone();
    shell.startup.ready = false;
    super::settings::open_create(shell, window, cx);
    cx.spawn_in(window, async move |this, cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            let done = this.update(cx, |shell, cx| {
                // The form selects the project it created.
                if shell.project.is_some() && shell.project != before {
                    shell.startup.ready = true;
                    shell.startup.step = Step::Done;
                    cx.notify();
                    return true;
                }
                shell.route != Route::Settings
            });
            if done.unwrap_or(true) {
                break;
            }
        }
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

fn mono_meta(text: impl Into<SharedString>) -> Div {
    div()
        .font_family(theme::MONO)
        .text_size(px(theme::TEXT_META))
        .text_color(c(theme::TEXT_SUBTLE))
        .child(text.into())
}

fn panel_title(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(18.))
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
            .text_size(px(theme::TEXT_META))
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
                .text_size(px(theme::TEXT_SECONDARY))
                .child(marker)
                .child(label.child(tr(key))),
        );
    }
    row
}

// ---------------------------------------------------------------- step 1: tools

/// The command of a missing harness, with a copy button.
fn install_hint(harness: &str, cx: &mut Context<Shell>) -> Option<Div> {
    let command = harness_check::install_command(harness)?;
    let copy = icon_button(
        SharedString::from(format!("onboarding-copy-{harness}")),
        AppIcon::Copy,
        tr("ui.onboarding.tools.copy"),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(move |_, _, _, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(command.to_owned()));
    }));
    Some(
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(muted(tr("ui.onboarding.tools.install")))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(mono_block(command).flex_1().min_w_0().py_2())
                    .child(copy),
            ),
    )
}

/// One harness: found (version, path) or not found (how to install it).
fn tool_row(h: &HarnessHealth, cx: &mut Context<Shell>) -> Div {
    let name = harness_check::label(&h.harness).to_owned();
    let (mark, status): (Icon, SharedString) = if h.installed {
        let status = match (&h.logged_in, &h.version) {
            (Some(false), _) => trf(
                "ui.onboarding.tools.logged_out",
                &[("program", h.harness.clone())],
            ),
            (_, Some(version)) => trf(
                "ui.onboarding.tools.found_version",
                &[("version", version.clone())],
            ),
            (_, None) => tr("ui.onboarding.tools.found"),
        };
        (
            icon_colored(AppIcon::CircleCheck, ICON, theme::SUCCESS),
            status,
        )
    } else {
        (
            icon_colored(AppIcon::CircleX, ICON, theme::TEXT_SUBTLE),
            tr("ui.onboarding.tools.missing"),
        )
    };
    let mut info = div().flex().flex_col().gap_1().flex_1().min_w_0().child(
        div()
            .flex()
            .flex_wrap()
            .items_baseline()
            .gap_x_2()
            .child(div().font_weight(FontWeight::SEMIBOLD).child(name))
            .child(muted(status)),
    );
    if let Some(path) = h.path.as_ref().filter(|_| h.installed) {
        info = info.child(mono_meta(path.display().to_string()));
    }
    if !h.installed
        && let Some(hint) = install_hint(&h.harness, cx)
    {
        info = info.child(div().pt_1().child(hint));
    }
    div()
        .flex()
        .items_start()
        .gap_3()
        .py_3()
        .child(div().pt(px(2.)).child(mark))
        .child(info)
}

/// A harness while the check runs.
fn checking_row(harness: &str) -> Div {
    div()
        .flex()
        .items_center()
        .gap_3()
        .py_3()
        .child(div().px(px(3.)).child(status_dot(Some(theme::RUNNING))))
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(harness_check::label(harness).to_owned()),
        )
        .child(muted(tr("ui.onboarding.tools.checking")))
}

fn tools(cx: &mut Context<Shell>) -> AnyElement {
    let health = harness_check::health();
    let checking = harness_check::checking();
    let mut list = div().flex().flex_col();
    match &health {
        Some(health) if !checking => {
            for (i, h) in health.iter().enumerate() {
                let row = tool_row(h, cx);
                list = list.child(if i > 0 {
                    row.border_t_1().border_color(c(theme::BORDER))
                } else {
                    row
                });
            }
        }
        _ => {
            for (i, harness) in harness_check::KNOWN.iter().enumerate() {
                let row = checking_row(harness);
                list = list.child(if i > 0 {
                    row.border_t_1().border_color(c(theme::BORDER))
                } else {
                    row
                });
            }
        }
    }
    let found = health
        .as_deref()
        .map_or(0, |h| h.iter().filter(|h| h.installed).count());
    let missing = health
        .as_deref()
        .map_or(0, |h| h.iter().filter(|h| !h.installed).count());
    let mut panel = card()
        .w_full()
        .px_5()
        .pt_4()
        .pb_2()
        .gap_1()
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_baseline()
                .justify_between()
                .gap_2()
                .child(section_label(tr("ui.onboarding.tools.heading")))
                .child(
                    div()
                        .text_size(px(theme::TEXT_META))
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(tr("ui.onboarding.tools.no_quota")),
                ),
        )
        .child(list);
    // What the result means, in one or two sentences.
    let summary = match (checking || health.is_none(), found, missing) {
        (true, _, _) => None,
        (false, 0, _) => Some(tr("ui.onboarding.tools.none")),
        (false, _, 0) => None,
        (false, _, _) => Some(tr("ui.onboarding.tools.some")),
    };
    if let Some(summary) = summary {
        panel = panel.child(
            div()
                .py_3()
                .border_t_1()
                .border_color(c(theme::BORDER))
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(summary),
        );
    }
    let mut actions = div().flex().flex_wrap().items_center().gap_2().child(
        button_with_icon(
            "onboarding-tools-continue",
            AppIcon::ChevronRight,
            tr("ui.onboarding.tools.continue"),
            BtnKind::Primary,
        )
        .on_click(cx.listener(|shell, _, _, cx| {
            shell.startup.step = Step::Root;
            cx.notify();
        })),
    );
    if checking {
        actions = actions.child(disabled(button_with_icon(
            "onboarding-tools-recheck",
            AppIcon::Refresh,
            tr("ui.onboarding.tools.checking"),
            BtnKind::Secondary,
        )));
    } else if missing > 0 {
        actions = actions.child(
            button_with_icon(
                "onboarding-tools-recheck",
                AppIcon::Refresh,
                tr("ui.onboarding.tools.check_again"),
                BtnKind::Secondary,
            )
            .on_click(cx.listener(|_, _, window, cx| check_again(window, cx))),
        );
    }
    if found == 0 && !checking && health.is_some() {
        actions = actions.child(muted(tr("ui.onboarding.tools.later")));
    }
    let page = page()
        .child(stepper(Step::Tools))
        .child(page_title(tr("ui.onboarding.title")))
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(tr("ui.onboarding.tools.intro1"))
                .child(tr("ui.onboarding.tools.intro2")),
        )
        .child(panel)
        .child(actions);
    scroll("onboarding-tools", page)
}

// ---------------------------------------------------------------- step 2: root folder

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
    let mut page = page();
    // From a failed start, the root folder is chosen again: not a first run.
    if !shell.startup.choosing {
        page = page.child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .child(stepper(Step::Root))
                .child(
                    button_with_icon(
                        "onboarding-back",
                        AppIcon::Back,
                        tr("ui.onboarding.back"),
                        BtnKind::Ghost,
                    )
                    .on_click(cx.listener(|shell, _, _, cx| {
                        shell.startup.step = Step::Tools;
                        cx.notify();
                    })),
                ),
        );
    }
    let page = page
        .child(page_title(tr("ui.onboarding.root.title")))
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

// ---------------------------------------------------------------- service panels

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

/// One line for the failure: the global settings screen shows it next to the service state.
pub fn failure_text(failure: &Failure) -> String {
    let t = |key: &str, args: &[(&str, String)]| trf(key, args).to_string();
    match failure {
        _ if failure.cause() == Cause::PortBusy => t("ui.service.failure.port_in_use", &[]),
        Failure::NoBinary => t("ui.service.failure.no_binary", &[]),
        Failure::Spawn(detail) => t("ui.service.failure.spawn", &[("detail", detail.clone())]),
        Failure::Exited(_) => t("ui.service.failure.exited", &[]),
        Failure::Timeout => t("ui.service.failure.timeout", &[]),
        Failure::Lost => t("ui.service.failure.lost", &[]),
        Failure::Remote(url) => t("ui.service.failure.remote", &[("url", url.clone())]),
        Failure::StopRefused => t("ui.service.failure.stop_refused", &[]),
        Failure::TokenRefused => t("ui.service.failure.token_refused", &[]),
    }
}

/// Title, what happened and what to do, for the connection screen.
struct Explained {
    title: SharedString,
    lines: Vec<SharedString>,
    next: Vec<SharedString>,
    /// Another root folder may help (not for a busy port or a foreign service).
    root_may_help: bool,
}

fn explain(failure: &Failure, port: u16) -> Explained {
    let port_text = || port.to_string();
    match failure.cause() {
        Cause::PortBusy => Explained {
            title: trf("ui.service.cause.port.title", &[("port", port_text())]),
            lines: vec![tr("ui.service.cause.port.text")],
            next: vec![
                tr("ui.service.cause.port.next"),
                trf(
                    "ui.service.cause.port.other_port",
                    &[("port", port.saturating_add(1).to_string())],
                ),
            ],
            root_may_help: false,
        },
        Cause::ServiceNotFound => Explained {
            title: tr("ui.service.cause.missing.title"),
            lines: vec![tr("ui.service.cause.missing.text")],
            next: vec![tr("ui.service.cause.missing.next")],
            root_may_help: false,
        },
        Cause::TokenRefused => Explained {
            title: tr("ui.service.cause.token.title"),
            lines: vec![tr("ui.service.cause.token.text")],
            next: vec![tr("ui.service.cause.token.next")],
            root_may_help: false,
        },
        Cause::Other => Explained {
            title: tr("ui.service.cause.other.title"),
            lines: vec![failure_text(failure).into()],
            next: vec![tr("ui.service.cause.other.next")],
            root_may_help: matches!(failure, Failure::Exited(_) | Failure::Timeout),
        },
    }
}

fn failed(shell: &Shell, failure: &Failure, cx: &mut Context<Shell>) -> AnyElement {
    let port = shell
        .service
        .url()
        .as_deref()
        .and_then(service_process::local_port)
        .unwrap_or(DEFAULT_PORT);
    let explained = explain(failure, port);
    let mut panel = card()
        .w_full()
        .p_6()
        .gap_3()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(icon_colored(AppIcon::CircleAlert, ICON, theme::DANGER))
                .child(panel_title(explained.title)),
        )
        .children(explained.lines.into_iter().map(|l| div().child(l)));
    if failure.cause() == Cause::Other
        && let Failure::Exited(output) = failure
        && !output.is_empty()
    {
        panel = panel
            .child(section_label(tr("ui.service.failure.output")))
            .child(mono_block(output.clone()));
    }
    panel = panel.child(
        div()
            .flex()
            .flex_col()
            .gap_1()
            .pt_1()
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .children(explained.next.into_iter().map(|l| div().child(l))),
    );
    let log = service_process::data_layout().map(|l| l.service_log());
    if let Some(log) = log.as_ref().filter(|l| l.is_file()) {
        panel = panel.child(mono_meta(trf(
            "ui.service.log",
            &[("path", log.display().to_string())],
        )));
    }
    let mut actions = div().flex().flex_wrap().gap_2().pt_1().child(
        button_with_icon(
            "service-retry",
            AppIcon::Refresh,
            tr("ui.service.retry"),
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
    if explained.root_may_help {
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
        ServiceState::NeedsRoot if shell.startup.step == Step::Tools => tools(cx),
        ServiceState::NeedsRoot => welcome(shell, cx),
        _ if shell.startup.choosing => welcome(shell, cx),
        ServiceState::Failed(failure) => failed(shell, &failure, cx),
        ServiceState::Connecting | ServiceState::Running { .. } => connecting(),
    }
}

// ---------------------------------------------------------------- step 3 and done

/// A calm line saying which harnesses of `used` are not installed, or `None`. For the screens
/// that show agents (header, agent page): call it with the harnesses they use.
pub fn harness_notice(used: &[&str]) -> Option<Div> {
    let text = harness_check::missing_notice(used)?;
    Some(
        div()
            .flex()
            .items_start()
            .gap_2()
            .px_3()
            .py_2()
            .rounded(theme::radius_small())
            .bg(c(theme::SURFACE_MUTED))
            .text_size(px(theme::TEXT_SECONDARY))
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .child(div().pt(px(2.)).child(icon(AppIcon::Info, ICON_SMALL)))
            .child(div().flex_1().min_w_0().child(text)),
    )
}

fn first_project(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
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
            .child(icon_colored(AppIcon::CircleCheck, ICON, theme::SUCCESS))
            .child(div().child(tr("ui.onboarding.project.root_ready"))),
    );
    if let Some(root) = root {
        panel = panel.child(mono_meta(root));
    }
    panel = panel
        .child(
            div()
                .pt_2()
                .child(panel_title(tr("ui.onboarding.project.title"))),
        )
        .child(muted(tr("ui.onboarding.ready.help")))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_2()
                .pt_1()
                .child(
                    button_with_icon(
                        "ready-first-project",
                        AppIcon::Plus,
                        tr("ui.onboarding.ready.first_project"),
                        BtnKind::Primary,
                    )
                    .on_click(cx.listener(create_first_project_click)),
                )
                .child(
                    button("ready-later", tr("ui.onboarding.later"), BtnKind::Secondary).on_click(
                        cx.listener(|shell, _, window, cx| {
                            shell.startup.ready = false;
                            shell.go(Route::Board, window, cx);
                        }),
                    ),
                ),
        );
    scroll("ready", page().child(stepper(Step::Project)).child(panel))
}

fn create_first_project_click(
    shell: &mut Shell,
    _: &ClickEvent,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    create_first_project(shell, window, cx);
}

fn done(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
    let project = shell
        .project
        .clone()
        .or_else(|| shell.store.projects.first().map(|p| p.id.clone()))
        .map(|p| super::settings::project_name(shell, &p));
    let mut panel = card().w_full().p_6().gap_3().child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(icon_colored(AppIcon::CircleCheck, ICON, theme::SUCCESS))
            .child(panel_title(tr("ui.onboarding.done.title"))),
    );
    if let Some(project) = project {
        panel =
            panel.child(div().child(trf("ui.onboarding.done.project", &[("project", project)])));
    }
    panel = panel.child(
        div()
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .child(tr("ui.onboarding.done.next")),
    );
    // Said only when no harness at all can run an agent: the first task would wait forever.
    let none_installed = harness_check::KNOWN
        .iter()
        .all(|h| harness_check::is_missing(h));
    if none_installed && let Some(notice) = harness_notice(&harness_check::KNOWN) {
        panel = panel.child(notice);
    }
    panel = panel.child(
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .pt_1()
            .child(
                button_with_icon(
                    "done-new-task",
                    AppIcon::Plus,
                    tr("ui.onboarding.done.new_task"),
                    BtnKind::Primary,
                )
                .on_click(cx.listener(|shell, _, window, cx| {
                    shell.startup.ready = false;
                    shell.go(Route::NewTask, window, cx);
                })),
            )
            .child(
                button("done-later", tr("ui.onboarding.later"), BtnKind::Secondary).on_click(
                    cx.listener(|shell, _, window, cx| {
                        shell.startup.ready = false;
                        shell.go(Route::Board, window, cx);
                    }),
                ),
            ),
    );
    scroll("done", page().child(stepper(Step::Done)).child(panel))
}

/// After the first root folder: the first project, then the done panel.
pub fn render_ready(shell: &mut Shell, cx: &mut Context<Shell>) -> AnyElement {
    if shell.startup.step == Step::Done || !shell.store.projects.is_empty() {
        done(shell, cx)
    } else {
        first_project(shell, cx)
    }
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
        .child(img(honeypot_ui::logo::header_logo()).size(px(24.)))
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
    // Not `super::*`: the GPUI prelude has a `test` macro of its own.
    use super::{Failure, Step, explain};

    #[test]
    fn each_cause_says_what_to_do() {
        let busy = Failure::Exited("address already in use (os error 10048)".into());
        let e = explain(&busy, 7420);
        assert!(e.title.contains("7420"), "{}", e.title);
        assert!(e.next.iter().any(|l| l.contains("7421")));
        assert!(!e.root_may_help);
        for failure in [Failure::NoBinary, Failure::TokenRefused] {
            let e = explain(&failure, 7420);
            assert!(!e.next.is_empty() && !e.root_may_help);
        }
        // An unknown exit may come from the root folder: the screen offers another one.
        assert!(explain(&Failure::Exited("invalid root folder".into()), 7420).root_may_help);
        assert!(!explain(&Failure::Remote("http://10.0.0.2:7420".into()), 7420).root_may_help);
    }

    #[test]
    fn the_steps_are_in_order() {
        assert!(Step::Tools < Step::Root && Step::Root < Step::Project);
        assert!(Step::Project < Step::Done);
    }
}
