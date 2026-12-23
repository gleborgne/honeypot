//! The page of a task never started: its name, what to do, its files, its projects, then the
//! rarer options folded under them. What is typed is saved on its own, a moment after the last
//! key. The name and the criteria are edited the same way on a started task ([`details`]).

use std::collections::HashSet;
use std::time::Duration;

use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::*;
use honeypot_core::TaskId;

use crate::app::Shell;
use crate::screens::delete_task;
use crate::screens::description::{self};
use crate::screens::link_picker;
use crate::screens::pickers::Place;
use honeypot_client::board::BoardTask;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};

mod autosave;
pub mod dialog;
mod fields;
mod launching;
mod options_card;
mod top_bar;

use autosave::{edited, sync};
use fields::{Fields, lines};
use launching::{receive, set_links};
use options_card::{label, options_card};
use top_bar::{blocked, note, top_bar};

/// Pause in the typing before it is saved.
const SAVE_AFTER: Duration = Duration::from_millis(700);

pub struct PrepareState {
    task: Option<TaskId>,
    /// The task shown in the window over the Projects view (`dialog.rs`).
    dialog: Option<TaskId>,
    title: Entity<InputState>,
    text: Entity<TextareaState>,
    criteria: Entity<TextareaState>,
    /// What the service has.
    saved: Fields,
    /// The board's copy at the last look.
    seen: Fields,
    /// Counts the edits: only the timer of the last one saves.
    edits: u64,
    saving: bool,
    /// The last save was refused.
    failed: bool,
    /// The launch is on its way.
    starting: bool,
    launcher: Option<String>,
    mode: WorkMode,
    /// Repos left out of the run.
    without: HashSet<String>,
    options_open: bool,
    when: Entity<InputState>,
    dep_search: Entity<InputState>,
    notice: Option<&'static str>,
}

impl PrepareState {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let title =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr("ui.prepare.title_hint")));
        let text = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(7, 22)
                .placeholder(tr("ui.new.placeholder"))
        });
        let criteria = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 10)
                .placeholder(tr("ui.new_task.criteria_placeholder"))
        });
        let when = cx
            .new(|cx| InputState::new(window, cx).placeholder(tr("ui.new_task.when_placeholder")));
        let dep_search =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr("ui.new_task.depends_search")));
        cx.subscribe_in(&title, window, Self::typed).detach();
        cx.subscribe_in(&text, window, Self::typed_area).detach();
        cx.subscribe_in(&criteria, window, Self::typed_area)
            .detach();
        cx.subscribe_in(
            &dep_search,
            window,
            |_: &mut Shell, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            },
        )
        .detach();
        Self {
            task: None,
            dialog: None,
            title,
            text,
            criteria,
            saved: Fields::default(),
            seen: Fields::default(),
            edits: 0,
            saving: false,
            failed: false,
            starting: false,
            launcher: None,
            mode: WorkMode::Worktree,
            without: HashSet::new(),
            options_open: false,
            when,
            dep_search,
            notice: None,
        }
    }

    fn typed(
        shell: &mut Shell,
        _: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        edited(shell, event, window, cx);
    }

    fn typed_area(
        shell: &mut Shell,
        _: &Entity<TextareaState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        edited(shell, event, window, cx);
    }

    fn fields(&self, cx: &App) -> Fields {
        Fields {
            title: self.title.read(cx).value().to_string(),
            description: self.text.read(cx).value().to_string(),
            criteria: lines(&self.criteria.read(cx).value()),
        }
    }

    /// The task is gone: nothing of it is saved any more.
    pub fn forget(&mut self, task: &TaskId) {
        if self.task.as_ref() == Some(task) {
            self.task = None;
        }
    }
}

fn block(title: &str, content: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(label(tr(title)))
        .child(content)
}

fn criteria(shell: &Shell) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(Textarea::new(&shell.prepare.criteria).aria_label(tr("ui.prepare.criteria")))
        .child(muted(tr("ui.prepare.criteria_hint")))
}

/// What to do; a pasted picture or file joins the files of the task.
fn text_box(shell: &Shell, cx: &mut Context<Shell>) -> Textarea {
    let weak = cx.weak_entity();
    Textarea::new(&shell.prepare.text)
        .aria_label(tr("ui.prepare.what"))
        .on_paste(move |item, window, app| {
            let files = description::incoming(item);
            if files.is_empty() {
                return false;
            }
            // After the paste action: the box is still busy with it.
            let weak = weak.clone();
            window.defer(app, move |window, app| {
                let _ = weak.update(app, |shell, cx| receive(shell, files, window, cx));
            });
            true
        })
}

fn files_block(shell: &Shell, task: &BoardTask, cx: &mut Context<Shell>) -> Div {
    let chips = shell
        .store
        .task(&task.id)
        .map(|card| description::chips(shell, card, cx))
        .unwrap_or_default();
    let files = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(
            square_button(
                "prepare-attach",
                AppIcon::Attach,
                vec![tr("ui.files.add")],
                SquareKind::Outline,
            )
            .on_click(cx.listener(|_, _, window, cx| description::pick_files(receive, window, cx))),
        )
        .children(chips)
        .child(muted(tr("ui.files.hint")));
    block("ui.prepare.files", files).children(description::failures_box(shell, &task.id, cx))
}

fn links_block(shell: &Shell, task: &BoardTask, cx: &mut Context<Shell>) -> Div {
    let projects = div()
        .flex()
        .flex_col()
        .gap_2()
        .child(link_picker::chips(
            shell,
            Place::Prepare,
            &task.links(),
            set_links,
            cx,
        ))
        .child(muted(tr("ui.thread.projects.hint")));
    block("ui.prepare.projects", projects)
}

/// The page of a task never started.
pub fn render(
    shell: &mut Shell,
    task: &BoardTask,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    sync(shell, task, window, cx);
    let shell: &Shell = shell;
    let st = &shell.prepare;
    let what = card()
        .rounded(theme::radius_section())
        .gap(px(22.))
        .p_6()
        .child(block("ui.prepare.what", text_box(shell, cx)))
        .child(files_block(shell, task, cx))
        .child(links_block(shell, task, cx));
    let notice = st.notice.map(|key| note(AppIcon::CircleAlert, tr(key)));
    div()
        .id("prepare")
        .size_full()
        .overflow_y_scroll()
        .bg(c(theme::BG))
        .drag_over::<ExternalPaths>(|style, _, _, _| style.bg(c(theme::SURFACE_SOFT)))
        .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
            description::take_drop(this, paths, receive, window, cx)
        }))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(20.))
                .w_full()
                .max_w(px(908.))
                .mx_auto()
                .px_6()
                .py_6()
                .child(top_bar(shell, task, cx))
                .children(notice)
                .children(blocked(shell, task))
                .child(
                    Input::new(&st.title)
                        .appearance(false)
                        .aria_label(tr("ui.prepare.title"))
                        .h(px(48.))
                        .px_0()
                        .text_size(px(28.))
                        .line_height(px(38.))
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(what)
                .child(options_card(shell, task, cx)),
        )
        .into_any_element()
}

/// The name and the criteria of a task already started, saved as they are typed; then
/// "delete". At the end of its Description page.
pub fn details(
    shell: &mut Shell,
    task: &BoardTask,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Div {
    let mut column = div().flex().flex_col().gap(px(28.));
    if task.closed_at.is_none() {
        sync(shell, task, window, cx);
        let name = Input::new(&shell.prepare.title).aria_label(tr("ui.prepare.title"));
        column = column
            .child(block("ui.prepare.title", name))
            .child(block("ui.prepare.criteria", criteria(shell)));
    }
    let (id, title) = (task.id.clone(), task.title.clone());
    column.child(
        div().flex().child(
            tall(button_with_icon(
                "details-delete",
                AppIcon::Trash,
                tr("ui.delete_task.button"),
                BtnKind::Secondary,
            ))
            .on_click(cx.listener(move |this, _, window, cx| {
                delete_task::ask(this, &id, &title, window, cx)
            })),
        ),
    )
}

/// Demo: the page with its options unfolded.
pub fn demo_options(
    shell: &mut Shell,
    task: &TaskId,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    if let Some(task) = shell.store.board_task(task).cloned() {
        sync(shell, &task, window, cx);
    }
    shell.prepare.options_open = true;
}
