//! The first-launch guide, and what the app shows while the service is not running (spec §3, §4).
//!
//! The guide has one page per file, and its steps on the side (`steps.rs`):
//! 1. **Agents**: which coding agents work here, installing one and signing in to it
//!    (`tool_setup.rs`), then the main agent and the concierge;
//! 2. **Root folder**: a new one with these agents, or an existing one; then the service starts;
//! 3. **Projects**: the folders where an agent worked already, to add as projects;
//! 4. **Tastes**: the look and the notifications;
//! 5. **Ready**: the first task, written in place.
//!
//! It can be opened again from the settings: it then shows what is set, and changes only that.
//!
//! Also the "connecting" panel and the "connection failed" panel, which names the cause when it
//! is known (port taken, service not found, token refused) and always offers "Retry".

use std::time::Duration;

use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::*;

use crate::app::{Route, Shell};
use crate::screens::project_form::{set_text, text_input};
use crate::service_process::ServiceState;
use crate::{harness_check, setup, tool_setup};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};

mod agents;
mod connection;
mod header;
mod projects;
mod ready;
mod root_folder;
mod steps;
mod tastes;
mod tool_rows;
mod welcome;

pub use agents::harness_notice;
use connection::{connecting, failed};
pub use connection::{connecting_text, failed_text, failure_text};
pub use header::{dev_tag, minimal_header, service_chip_content};
pub use projects::{add_folders, takes_folders};

/// The pages of the guide, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Step {
    #[default]
    Welcome,
    Agents,
    Root,
    Projects,
    Tastes,
    Ready,
}

pub struct StartupState {
    new_path: Entity<InputState>,
    existing_path: Entity<InputState>,
    /// The code that the sign-in page gives.
    code: Entity<InputState>,
    /// What the first task has to do.
    first_text: Entity<TextareaState>,
    /// A failed start can lead back to the choice of the root folder.
    pub choosing: bool,
    /// The guide goes on although the root folder is set.
    pub ready: bool,
    pub step: Step,
    agents: agents::Choices,
    root: root_folder::Choices,
    projects: projects::Found,
    tastes: tastes::Tried,
    /// The project of the first task.
    first_project: Option<honeypot_core::ProjectId>,
    /// The loop of [`watch`] runs.
    watching: bool,
}

impl StartupState {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let default = setup::default_new_root()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let new_path = text_input(tr("ui.guide.root.pick"), window, cx);
        set_text(&new_path, default, window, cx);
        let first_text = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(5, 12)
                .placeholder(tr("ui.guide.ready.placeholder"))
        });
        cx.observe(&first_text, |_, _, cx| cx.notify()).detach();
        Self {
            new_path,
            existing_path: text_input(tr("ui.guide.root.pick"), window, cx),
            code: text_input(tr("ui.guide.sign_in.code"), window, cx),
            first_text,
            choosing: false,
            ready: false,
            step: Step::default(),
            agents: Default::default(),
            root: Default::default(),
            projects: Default::default(),
            tastes: Default::default(),
            first_project: None,
            watching: false,
        }
    }

    /// The same guide in another language: what is typed and chosen stays.
    pub fn rebuilt(&mut self, window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let mut new = Self::new(window, cx);
        for (from, to) in [
            (&self.new_path, &new.new_path),
            (&self.existing_path, &new.existing_path),
            (&self.code, &new.code),
        ] {
            let text = from.read(cx).value().to_string();
            set_text(to, text, window, cx);
        }
        let text = self.first_text.read(cx).value().to_string();
        new.first_text
            .update(cx, |state, cx| state.set_value(text, window, cx));
        new.choosing = self.choosing;
        new.ready = self.ready;
        new.step = self.step;
        new.agents = std::mem::take(&mut self.agents);
        new.root = std::mem::take(&mut self.root);
        new.projects = std::mem::take(&mut self.projects);
        new.tastes = std::mem::take(&mut self.tastes);
        new.first_project = self.first_project.take();
        new.watching = self.watching;
        new
    }
}

/// The guide takes the whole window: no header, no route.
pub fn shows_guide(shell: &Shell) -> bool {
    let startup = &shell.startup;
    !startup.choosing
        && match shell.service.state() {
            ServiceState::NeedsRoot => true,
            ServiceState::Connecting | ServiceState::Running { .. } => startup.ready,
            ServiceState::Failed(_) => false,
        }
}

fn is_running(shell: &Shell) -> bool {
    matches!(shell.service.state(), ServiceState::Running { .. })
}

/// Opens the guide again, from the settings. The first page has nothing to say twice.
pub fn open_again(shell: &mut Shell, cx: &mut Context<Shell>) {
    let startup = &mut shell.startup;
    startup.agents = Default::default();
    startup.projects = Default::default();
    startup.tastes = Default::default();
    startup.first_project = None;
    startup.step = Step::Agents;
    startup.ready = true;
    cx.notify();
}

/// The guide is over.
fn leave(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.startup.ready = false;
    shell.go(Route::Board, window, cx);
    cx.notify();
}

fn go(shell: &mut Shell, step: Step, cx: &mut Context<Shell>) {
    shell.startup.step = step;
    shell.store.error = None;
    shell.open_menu = None;
    cx.notify();
}

/// Draws again while a program works for the guide: nothing else says that it ended.
fn watch(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    fn at_work() -> bool {
        harness_check::checking() || tool_setup::busy()
    }
    if shell.startup.watching || !at_work() {
        return;
    }
    shell.startup.watching = true;
    cx.spawn_in(window, async move |this, cx| {
        loop {
            let pause = Duration::from_millis(200);
            cx.background_executor().timer(pause).await;
            let going = this.update(cx, |shell, cx| {
                shell.startup.watching = at_work();
                cx.notify();
                shell.startup.watching
            });
            if !going.unwrap_or(false) {
                return;
            }
        }
    })
    .detach();
}

/// The page of the guide, with its own bar and its steps.
pub fn render_guide(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    watch(shell, window, cx);
    match shell.startup.step {
        Step::Welcome => welcome::render(shell, window, cx),
        Step::Agents => agents::render(shell, window, cx),
        Step::Root => root_folder::render(shell, window, cx),
        Step::Projects => projects::render(shell, window, cx),
        Step::Tastes => tastes::render(shell, window, cx),
        Step::Ready => ready::render(shell, window, cx),
    }
}

/// The screen drawn instead of the route while the service is not running, outside the guide.
pub fn render_startup(shell: &mut Shell, cx: &mut Context<Shell>) -> AnyElement {
    match shell.service.state() {
        _ if shell.startup.choosing => root_folder::choose_again(shell, cx),
        ServiceState::Failed(failure) => failed(shell, &failure, cx),
        _ => connecting(shell.service.is_attached()),
    }
}

/// A demo of the guide (`--screen onboarding-…`).
pub fn demo(shell: &mut Shell, name: &str, cx: &mut Context<Shell>) {
    let startup = &mut shell.startup;
    startup.step = match name {
        "onboarding-root" | "onboarding-root-existing" => Step::Root,
        "onboarding-projects" | "onboarding-projects-none" => Step::Projects,
        "onboarding-tastes" => Step::Tastes,
        "onboarding-ready" | "onboarding-ready-none" => Step::Ready,
        "onboarding" => Step::Welcome,
        _ => Step::Agents,
    };
    match name {
        "onboarding-root-existing" => startup.root.existing = true,
        "onboarding-projects" => startup.projects.set_mock(false),
        "onboarding-projects-none" => startup.projects.set_mock(true),
        "onboarding-tools-off" => startup.agents.concierge_off = true,
        _ => {}
    }
    cx.notify();
}

// ---------------------------------------------------------------- shared by the pages

/// The buttons under a page.
fn footer() -> Div {
    div().flex().flex_wrap().items_center().gap_2()
}

fn spacer() -> Div {
    div().flex_1()
}

fn back(to: Step, cx: &mut Context<Shell>) -> Stateful<Div> {
    tall(button_with_icon(
        "guide-back",
        AppIcon::Back,
        tr("ui.guide.back"),
        BtnKind::Secondary,
    ))
    .on_click(cx.listener(move |shell, _, _, cx| go(shell, to, cx)))
}

/// The button that goes on, with its arrow. The caller adds the click.
fn onward(label: SharedString, kind: BtnKind) -> Stateful<Div> {
    tall(button("guide-next", label, kind))
        .gap_1p5()
        .child(icon(AppIcon::ChevronRight, ICON_SMALL))
}

/// A quiet way around the step.
fn quiet(id: &'static str, label: SharedString) -> Stateful<Div> {
    tall(button(id, label, BtnKind::Ghost)).font_weight(FontWeight::MEDIUM)
}

/// The title of a page and the sentence under it.
fn heading(title: SharedString, lead: SharedString) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .min_w_0()
        .child(page_title(title))
        .child(
            div()
                .max_w(px(620.))
                .text_size(theme::text_lead())
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(lead),
        )
}

/// A small line with its sign: a tip, or what the app does not do.
fn note(sign: AppIcon, text: SharedString) -> Div {
    div()
        .flex()
        .items_start()
        .gap_2()
        .text_size(theme::text_secondary())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(div().pt(px(2.)).child(icon(sign, ICON_SMALL)))
        .child(div().flex_1().min_w_0().child(text))
}

fn error_line(text: impl Into<SharedString>) -> Div {
    div()
        .px_3()
        .py_2()
        .rounded(theme::radius_small())
        .bg(c(theme::DANGER_BG))
        .border_1()
        .border_color(c(theme::DANGER_BORDER))
        .text_color(c(theme::DANGER))
        .text_size(theme::text_secondary())
        .child(text.into())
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

fn mono_meta(text: impl Into<SharedString>) -> Div {
    div()
        .font_family(theme::mono())
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(text.into())
}

fn panel_title(text: impl Into<SharedString>) -> Div {
    div()
        .font_family(theme::display())
        .text_size(theme::text_title())
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into())
}
