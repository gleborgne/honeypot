//! The page of a task never started: its name, what to do, its files, its projects, then the
//! rarer options folded under them. What is typed is saved on its own, a moment after the last
//! key. On a started task, [`started`] changes the name and the criteria the same way.

use std::collections::HashSet;
use std::time::Duration;

use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::*;
use honeypot_core::TaskId;

use crate::app::Shell;
use crate::dictation;
use crate::screens::agent_review;
use crate::screens::description::{self};
use crate::screens::launch_checks;
use crate::screens::link_picker;
use crate::screens::pickers::Place;
use crate::screens::points;
use honeypot_client::board::BoardTask;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::markdown_box::{BoxView, MarkdownBox};
use honeypot_ui::theme::{self, c};

mod autosave;
pub mod dialog;
mod fields;
mod launching;
mod options_card;
mod started;
mod top_bar;

use autosave::{edited, sync};
use fields::{Fields, lines};
use launching::{receive, set_links};
use options_card::{label, options_card};
pub use started::{criteria_section, name, name_input, start_naming, writes_criteria};
use top_bar::{blocked, note, top_bar};

/// Pause in the typing before it is saved.
const SAVE_AFTER: Duration = Duration::from_millis(700);

pub struct PrepareState {
    pub(super) task: Option<TaskId>,
    /// The task shown in the window over the Projects view (`dialog.rs`).
    dialog: Option<TaskId>,
    title: Entity<InputState>,
    text: MarkdownBox,
    /// The page shows `text`: on a started task the description has its own editor.
    writing: bool,
    criteria: Entity<TextareaState>,
    /// What the service has.
    saved: Fields,
    /// The board's copy at the last look.
    seen: Fields,
    /// Dropped on the next change, on launch or when leaving the task.
    save_timer: Option<Task<()>>,
    saving: bool,
    /// The last save was refused.
    failed: bool,
    /// The launch is on its way.
    starting: bool,
    launcher: Option<String>,
    engine: Option<super::launch_engine::Fields>,
    mode: WorkMode,
    /// On a started task: its name is being changed, or its criteria.
    naming: bool,
    listing: bool,
    /// Repos left out of the run.
    without: HashSet<String>,
    /// "Ask for a review at the end". `None`: as the last launch of the project.
    agent_review: Option<bool>,
    options_open: bool,
    when: Entity<InputState>,
    dep_search: Entity<InputState>,
    notice: Option<&'static str>,
}

impl PrepareState {
    pub fn dialog_open(&self) -> bool {
        self.dialog.is_some()
    }

    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let title =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr("ui.prepare.title_hint")));
        let text = MarkdownBox::new(tr("ui.new.placeholder"), window, cx);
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
        cx.subscribe_in(
            text.editor(),
            window,
            |shell: &mut Shell, _, event: &InputEvent, window, cx| {
                edited(shell, event, window, cx);
            },
        )
        .detach();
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
            writing: false,
            criteria,
            saved: Fields::default(),
            seen: Fields::default(),
            save_timer: None,
            saving: false,
            failed: false,
            starting: false,
            launcher: None,
            engine: None,
            mode: WorkMode::Worktree,
            naming: false,
            listing: false,
            without: HashSet::new(),
            agent_review: None,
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
        started::end_naming(shell, event, window, cx);
    }

    fn typed_area(
        shell: &mut Shell,
        _: &Entity<TextareaState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        edited(shell, event, window, cx);
        started::end_listing(shell, event, cx);
    }

    fn fields(&self, cx: &App) -> Fields {
        Fields {
            title: self.title.read(cx).value().to_string(),
            description: self.text.value(cx),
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

/// The text of `task` when its page is the one being written.
pub fn written(shell: &Shell, task: &TaskId) -> Option<MarkdownBox> {
    let st = &shell.prepare;
    (st.writing && st.task.as_ref() == Some(task)).then(|| st.text.clone())
}

fn block(title: &str, content: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(label(tr(title)))
        .child(content)
}

fn criteria(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let field = &shell.prepare.criteria;
    let area = Textarea::new(field).aria_label(tr("ui.prepare.criteria"));
    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(dictation::beside(field, area, cx))
        .child(muted(tr("ui.prepare.criteria_hint")))
}

/// What to do; a pasted picture or file joins the files of the task.
fn text_box(shell: &Shell, task: &BoardTask, window: &mut Window, cx: &mut Context<Shell>) -> Div {
    let text = &shell.prepare.text;
    let pictures = shell
        .store
        .task(&task.id)
        .map(|card| description::page_pictures(shell, &card.project, &card.id, text, cx))
        .unwrap_or_default();
    let view = BoxView {
        id: "prepare-text",
        label: tr("ui.prepare.what"),
        pictures,
        on_paste: description::on_paste(receive, cx),
        tools: description::tools("prepare-attach", receive, cx),
        voice: description::voice("prepare-dictate", text, cx),
        toggle: true,
        framed: true,
        rows: 10,
        tallest: None,
        enlarges: true,
        busy: false,
    };
    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(text.view(view, window, cx))
        .child(muted(tr("ui.files.hint")))
}

/// The points noted on the task: the ticked ones go with the launch.
fn points_block(shell: &Shell, task: &BoardTask, cx: &mut Context<Shell>) -> Div {
    let id = task.id.clone();
    let add = button_with_icon(
        "prepare-add-point",
        AppIcon::Plus,
        tr("ui.points.add"),
        BtnKind::Secondary,
    )
    .on_click(cx.listener(move |this, _, window, cx| {
        points::note_at(this, Some(id.clone()), None, window, cx)
    }));
    let content = div()
        .flex()
        .flex_col()
        .gap_2()
        .children(points::list(shell, task, cx))
        .child(div().flex().child(add));
    block("ui.points.title", content)
}

/// The files of the task; nothing when it has none.
fn files_block(shell: &Shell, task: &BoardTask, cx: &mut Context<Shell>) -> Option<Div> {
    let chips = shell
        .store
        .task(&task.id)
        .map(|card| description::chips(shell, card, cx))
        .unwrap_or_default();
    let failures = description::failures_box(shell, &task.id, cx);
    (!chips.is_empty() || failures.is_some()).then(|| {
        let row = div().flex().flex_wrap().items_center().gap_2();
        block("ui.prepare.files", row.children(chips)).children(failures)
    })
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

/// Plans the launch prepared on the page for `at`.
pub fn later(shell: &mut Shell, at: &str, window: &mut Window, cx: &mut Context<Shell>) {
    let task = shell.prepare.task.clone();
    let task = task.and_then(|id| shell.store.board_task(&id).cloned());
    if let Some(task) = task {
        launching::plan_at(shell, &task, at.to_owned(), window, cx);
    }
}

/// The page of a task never started.
pub fn render(
    shell: &mut Shell,
    task: &BoardTask,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    sync(shell, task, window, cx);
    fn access(shell: &mut Shell) -> Option<&mut Option<super::launch_engine::Fields>> {
        Some(&mut shell.prepare.engine)
    }
    let launcher = launching::launcher(shell, task);
    super::launch_engine::sync(
        shell,
        Place::Prepare,
        &task.projects,
        launcher.as_deref(),
        access,
        window,
        cx,
    );
    shell.prepare.writing = true;
    let shell: &Shell = shell;
    let st = &shell.prepare;
    let suggestion =
        super::launch::title_suggestion(shell, task, &st.title.read(cx).value(), &task.projects)
            .map(|title| {
                super::launch::title_button(
                    title,
                    "prepare-suggested-title",
                    cx,
                    |shell, title, window, cx| {
                        shell
                            .prepare
                            .title
                            .update(cx, |input, cx| input.set_value(title, window, cx));
                    },
                )
            });
    let what = card()
        .rounded(theme::radius_section())
        .gap(px(22.))
        .p_6()
        .child(block("ui.prepare.what", text_box(shell, task, window, cx)))
        .child(points_block(shell, task, cx))
        .children(files_block(shell, task, cx))
        .child(links_block(shell, task, cx));
    let subject = launching::subject(shell, task);
    let (checks, _) = launch_checks::view(shell, subject.as_ref(), cx);
    let notice = st.notice.map(|key| note(AppIcon::CircleAlert, tr(key)));
    let review = agent_review::launch_option(
        shell,
        Place::Prepare,
        task.projects.first(),
        st.agent_review,
        |shell, on| shell.prepare.agent_review = Some(on),
        cx,
    );
    let review = review.map(|review| {
        card()
            .rounded(theme::radius_section())
            .px_6()
            .py_4()
            .child(review)
    });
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
                .children(st.engine.as_ref().map(|engine| {
                    card().p_4().child(super::launch_engine::render(
                        shell,
                        Some(engine),
                        super::engine_fields::ModelPlace::Prepare,
                        access,
                        cx,
                    ))
                }))
                .children(notice)
                .children(blocked(shell, task))
                .children(checks)
                .child(dictation::beside(
                    &st.title,
                    Input::new(&st.title)
                        .appearance(false)
                        .aria_label(tr("ui.prepare.title"))
                        .h(px(48.))
                        .px_0()
                        .font_family(theme::display())
                        .text_size(theme::text_page_title())
                        .line_height(px(38.))
                        .font_weight(FontWeight::SEMIBOLD),
                    cx,
                ))
                .children(suggestion)
                .child(what)
                .children(review)
                .child(options_card(shell, task, cx)),
        )
        .into_any_element()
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
