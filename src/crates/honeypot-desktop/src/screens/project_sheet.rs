//! The sheet of a project (spec §9): a window over any screen, with what the project is, its
//! conversation, its memory, its pull requests and what is planned. Closed, the screen behind is
//! as it was. What each page says is worked out by `honeypot_view::project_sheet`.

use std::collections::HashMap;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use honeypot_client::TranscriptEntry;
use honeypot_core::ProjectId;

use crate::app::{Route, Shell};
use crate::screens::conversation::{Composer, WriteTo};
use crate::screens::{new_task, projects, settings};
use crate::store::{Problem, Store};
use crate::task_windows;
use honeypot_client::config::ProjectConfigFile;
use honeypot_client::project_sheet::{LaunchError, SheetChange, SheetChanged};
use honeypot_client::{ChatDetail, ClientError, ClientResult};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::layers;
use honeypot_ui::layout::viewport_width;
use honeypot_ui::theme::{self, c};
use honeypot_ui::zones;
use honeypot_view::project_sheet::{Page, Sheet, place};

mod demos;
mod guide;
mod memory;
mod opener;
mod overview;
mod parts;
mod planned;
mod pulls;
mod repeat_form;
mod talk;

pub use demos::demo;
pub use opener::{one_of_projects, project_icon, project_label, sheet_button};
pub use talk::{reader, send};

const LAYER: &str = "project-sheet-scrim";
const WIDTH: f32 = 1120.;
const HEIGHT: f32 = 800.;
/// Under this width of the window, the menu is icons only.
const WITH_NAMES: f32 = 860.;

/// The sheets of the app: one at most is open.
pub struct ProjectSheets {
    open: Option<Open>,
    composer: Composer,
    /// What was being written in the conversations, kept when the sheet closes.
    drafts: HashMap<ProjectId, String>,
}

struct Open {
    project: ProjectId,
    page: Page,
    said: Sheet,
    /// The words behind the conversation.
    chat: Option<ChatDetail>,
    /// `project.yaml` and `AGENTS.md`.
    file: Option<ProjectConfigFile>,
    talk_scroll: ScrollHandle,
    fact: Option<memory::FactEdit>,
    /// The fact just refused, to undo.
    refused: Option<(String, SharedString)>,
    guide: Option<guide::GuideEdit>,
    form: Option<repeat_form::RepeatForm>,
    ask: Option<Ask>,
    /// The user wants to close it and something is not saved.
    leaving: bool,
    /// Something was asked of the service: one thing at a time.
    busy: bool,
}

/// A question before something that is not undone.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Ask {
    RemoveRepeat(String),
    ForgetTalk,
}

impl ProjectSheets {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        Self {
            open: None,
            composer: Composer::new(
                tr("ui.sheet.talk.placeholder"),
                WriteTo::Project,
                window,
                cx,
            ),
            drafts: HashMap::new(),
        }
    }

    /// The same in another language.
    pub fn say_hints(&mut self, window: &mut Window, cx: &mut Context<Shell>) {
        let hint = tr("ui.sheet.talk.placeholder");
        self.composer.say_hint(hint, window, cx);
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn composer(&mut self) -> &mut Composer {
        &mut self.composer
    }
}

impl Open {
    fn has_unsaved(&self, cx: &App) -> bool {
        self.fact.as_ref().is_some_and(|edit| edit.changed(cx))
            || self.guide.as_ref().is_some_and(|edit| edit.changed(cx))
            || self.form.as_ref().is_some_and(|form| form.changed(cx))
    }

    /// Takes what the service says now. What is not read yet stays as it was.
    fn read(&mut self, store: &mut Store) {
        fn take<T>(store: &mut Store, slot: &mut Option<T>, read: ClientResult<T>) {
            if let Some(value) = store.keep(read) {
                *slot = Some(value);
            }
        }
        let client = store.client.clone();
        let project = &self.project;
        let said = &mut self.said;
        take(store, &mut said.overview, client.project_overview(project));
        take(store, &mut said.memory, client.project_memory(project));
        take(store, &mut said.pulls, client.project_pulls(project));
        take(store, &mut said.repeats, client.project_repeats(project));
        take(store, &mut said.talk, client.project_conversation(project));
        let chat = said.talk.as_ref().and_then(|t| t.conversation.chat.clone());
        match chat {
            Some(id) => {
                if self.chat.as_ref().is_some_and(|c| c.summary.id != id) {
                    self.chat = None;
                }
                take(store, &mut self.chat, client.chat(&id));
            }
            None => self.chat = None,
        }
    }
}

/// The project whose sheet is open.
pub(super) fn shown(shell: &Shell) -> Option<ProjectId> {
    Some(shell.sheets.open.as_ref()?.project.clone())
}

/// What was said in its conversation.
pub(super) fn entries(shell: &Shell) -> &[TranscriptEntry] {
    let chat = shell.sheets.open.as_ref().and_then(|o| o.chat.as_ref());
    chat.map_or(&[], |chat| &chat.entries)
}

/// Opens the sheet of `project` over the screen.
pub fn open(shell: &mut Shell, project: ProjectId, window: &mut Window, cx: &mut Context<Shell>) {
    if shell.sheets.open.as_ref().map(|open| &open.project) == Some(&project) {
        return;
    }
    if shell.sheets.is_open() && !leave(shell, cx) {
        return;
    }
    let words = shell.sheets.drafts.remove(&project).unwrap_or_default();
    let input = shell.sheets.composer.input.clone();
    input.update(cx, |input, cx| input.set_value(words, window, cx));
    shell.open_menu = None;
    shell.project_menu = false;
    layers::remember(window, cx);
    let mut sheet = Open {
        project,
        page: Page::default(),
        said: Sheet::default(),
        chat: None,
        file: None,
        talk_scroll: ScrollHandle::new(),
        fact: None,
        refused: None,
        guide: None,
        form: None,
        ask: None,
        leaving: false,
        busy: false,
    };
    sheet.read(&mut shell.store);
    shell.sheets.open = Some(sheet);
    read_file(shell, window, cx);
    cx.notify();
}

/// Reads `project.yaml` and `AGENTS.md`, off the screen.
fn read_file(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(project) = shell.sheets.open.as_ref().map(|open| open.project.clone()) else {
        return;
    };
    let read = project.clone();
    shell.call(
        window,
        cx,
        // A project whose file cannot be read still has a sheet.
        move |client| Ok(client.project_config(&read).ok()),
        move |shell, file, _, cx| {
            if let Some(open) = shell.sheets.open.as_mut().filter(|o| o.project == project) {
                open.file = file;
                cx.notify();
            }
        },
    );
}

/// Reads the open sheet again, with the rest of the screen.
pub fn reload(shell: &mut Shell) {
    if let Some(open) = shell.sheets.open.as_mut() {
        open.read(&mut shell.store);
    }
}

/// Esc: puts away what is open in the sheet, then the sheet. `false`: no sheet.
pub fn close(shell: &mut Shell, cx: &App) -> bool {
    let Some(open) = shell.sheets.open.as_mut() else {
        return false;
    };
    if open.ask.take().is_some() || std::mem::take(&mut open.leaving) {
        return true;
    }
    leave(shell, cx);
    true
}

/// Closes the sheet, or asks first when something typed would be lost. `false`: it stays.
pub fn leave(shell: &mut Shell, cx: &App) -> bool {
    let Some(open) = shell.sheets.open.as_mut() else {
        return true;
    };
    if open.has_unsaved(cx) {
        open.leaving = true;
        return false;
    }
    drop_sheet(shell, cx);
    true
}

fn drop_sheet(shell: &mut Shell, cx: &App) {
    let words = shell.sheets.composer.input.read(cx).value().to_string();
    if let Some(open) = shell.sheets.open.take()
        && !words.trim().is_empty()
    {
        shell.sheets.drafts.insert(open.project, words);
    }
}

fn turn_to(shell: &mut Shell, page: Page, cx: &mut Context<Shell>) {
    if let Some(open) = shell.sheets.open.as_mut() {
        open.page = page;
        open.ask = None;
        if page == Page::Talk {
            open.talk_scroll.scroll_to_bottom();
        }
    }
    cx.notify();
}

/// Asks the service for a change; `done` gets what it made. A refusal shows in the sheet.
fn change(
    shell: &mut Shell,
    what: SheetChange,
    window: &mut Window,
    cx: &mut Context<Shell>,
    done: impl FnOnce(&mut Shell, SheetChanged, &mut Window, &mut Context<Shell>) + 'static,
) {
    let Some(open) = shell.sheets.open.as_mut().filter(|open| !open.busy) else {
        return;
    };
    open.busy = true;
    open.ask = None;
    let project = open.project.clone();
    let rest = |shell: &mut Shell| {
        if let Some(open) = shell.sheets.open.as_mut() {
            open.busy = false;
        }
    };
    cx.notify();
    shell.call_or(
        None,
        window,
        cx,
        move |client| client.change_sheet(&project, what),
        move |shell, made, window, cx| {
            rest(shell);
            done(shell, made, window, cx);
        },
        move |shell, _, _| rest(shell),
    );
}

/// The same when nothing is left to do after.
fn simply(shell: &mut Shell, what: SheetChange, window: &mut Window, cx: &mut Context<Shell>) {
    change(shell, what, window, cx, |_, _, _, _| {});
}

/// The words of a refusal, in the sheet: the banner is behind it.
fn problem(store: &Store, cx: &mut Context<Shell>) -> Option<Div> {
    let Problem { text, .. } = store.error.clone()?;
    let dismiss = icon_button(
        "sheet-problem-close",
        AppIcon::Close,
        tr("ui.sheet.dismiss"),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(|this, _, _, cx| {
        this.store.error = None;
        cx.notify();
    }));
    Some(
        parts::strip(theme::DANGER_BG, theme::DANGER)
            .child(icon(AppIcon::Failure, ICON))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(crate::app::banner::sentence(&text)),
            )
            .child(dismiss),
    )
}

/// The task was created, and could not start.
fn say_not_started(shell: &mut Shell, error: Option<LaunchError>) {
    if let Some(error) = error {
        let key = format!("api.error.{}", error.code);
        let known = tr(&key);
        let why = if known == key.as_str() {
            error.message
        } else {
            known.to_string()
        };
        let text = trf("ui.sheet.card.not_started", &[("why", why)]);
        shell.store.error = Some(text.to_string().into());
    }
}

/// Something typed is not saved, and the user wants to close.
fn unsaved(cx: &mut Context<Shell>) -> Div {
    let go = button("sheet-leave", tr("ui.sheet.unsaved.leave"), BtnKind::Danger).on_click(
        cx.listener(|this, _, _, cx| {
            drop_sheet(this, cx);
            cx.notify();
        }),
    );
    let stay = button("sheet-stay", tr("ui.sheet.unsaved.stay"), BtnKind::Primary).on_click(
        cx.listener(|this, _, _, cx| {
            if let Some(open) = this.sheets.open.as_mut() {
                open.leaving = false;
            }
            cx.notify();
        }),
    );
    parts::strip(theme::YOUR_TURN_BG, theme::TEXT)
        .flex_wrap()
        .child(div().flex_1().min_w(px(200.)).child(tr("ui.sheet.unsaved")))
        .child(go)
        .child(stay)
}

fn edit_project(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(project) = shell.sheets.open.as_ref().map(|open| open.project.clone()) else {
        return;
    };
    if shell.route != Route::Settings {
        settings::open_dialog(shell, project, window, cx);
        return;
    }
    // The page behind is the one that edits it.
    if leave(shell, cx) {
        shell.set_project(Some(project), window, cx);
    }
}

fn head(shell: &Shell, open: &Open, named: bool, cx: &mut Context<Shell>) -> Div {
    let name = shell.store.project_name(&open.project);
    let words = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .child(muted(place(&shell.store.tree, &open.project)).truncate())
        .child(
            div()
                .truncate()
                .font_family(theme::display())
                .text_size(theme::text_page_title())
                .font_weight(FontWeight::SEMIBOLD)
                .child(name),
        );
    let create = cx.listener(|this: &mut Shell, _: &ClickEvent, window, cx| {
        let Some(project) = this.sheets.open.as_ref().map(|open| open.project.clone()) else {
            return;
        };
        new_task_in(this, project, window, cx);
    });
    let new = if named {
        let label = tr("ui.sheet.new_task");
        card_button(button_with_icon(
            "sheet-new-task",
            AppIcon::Plus,
            label,
            BtnKind::Primary,
        ))
    } else {
        let label = vec![tr("ui.sheet.new_task")];
        square_button("sheet-new-task", AppIcon::Plus, label, SquareKind::Primary)
    };
    let ghost = |id: &'static str, sign, label: &str| {
        square_button(id, sign, vec![tr(label)], SquareKind::Ghost)
    };
    let folder = open.project.clone();
    let folder =
        ghost("sheet-folder", AppIcon::FolderOpen, "ui.sheet.folder").on_click(cx.listener(
            move |this, _, window, cx| projects::open_folder(this, folder.clone(), window, cx),
        ));
    let terminal = projects::terminal_button(shell, &open.project, cx);
    let own_window = (shell.within.as_ref() != Some(&open.project)).then(|| {
        let project = open.project.clone();
        ghost("sheet-window", AppIcon::OwnWindow, "ui.task_window.open").on_click(cx.listener(
            move |this, _, window, cx| {
                if leave(this, cx) {
                    task_windows::show_project(this, &project, window, cx);
                }
                cx.notify();
            },
        ))
    });
    let edit = ghost("sheet-edit", AppIcon::Edit, "ui.sheet.edit")
        .on_click(cx.listener(|this, _, window, cx| edit_project(this, window, cx)));
    let close = ghost("sheet-close", AppIcon::Close, "ui.icons.close").on_click(cx.listener(
        |this, _, _, cx| {
            leave(this, cx);
            cx.notify();
        },
    ));
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .pl(px(24.))
        .pr_4()
        .py_4()
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(words)
        .child(new.on_click(create))
        .children(own_window)
        .child(folder)
        .children(terminal)
        .child(edit)
        .child(close)
}

fn menu(open: &Open, named: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let line = |page: Page| {
        let on = page == open.page;
        let badge = open.said.badge(page);
        let label: SharedString = match badge {
            0 => page.label().into(),
            n => trf(
                "ui.sheet.page.badge",
                &[("page", page.label()), ("n", n.to_string())],
            ),
        };
        let row = div()
            .id(SharedString::from(format!("sheet-{}", page.name())))
            .relative()
            .flex()
            .items_center()
            .gap(px(10.))
            .h(px(TALL))
            .px(px(10.))
            .rounded(theme::radius_small())
            .cursor_pointer()
            .role(Role::Tab)
            .aria_label(label.clone())
            .aria_selected(on)
            .when(on, |s| {
                s.bg(c(theme::SURFACE_MUTED))
                    .font_weight(FontWeight::SEMIBOLD)
            })
            .when(!on, |s| {
                s.text_color(c(theme::TEXT_STRONG_MUTED))
                    .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            })
            .on_click(cx.listener(move |this, _, _, cx| turn_to(this, page, cx)))
            .child(icon(page.icon(), ICON));
        let count = (badge > 0).then(|| parts::badge(badge));
        let row = focusable(row);
        if named {
            return row
                .child(div().flex_1().min_w_0().truncate().child(page.label()))
                .children(count);
        }
        let row = row.children(count.map(|n| n.absolute().top(px(-4.)).right(px(-4.))));
        with_tooltip(row, label)
    };
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap_1()
        .w(px(if named { 190. } else { 58. }))
        .p(px(10.))
        .bg(c(theme::SURFACE_SOFT))
        .border_r_1()
        .border_color(c(theme::BORDER))
        .rounded_bl(theme::radius_section())
        .id("sheet-menu")
        .role(Role::TabList)
        .children(Page::ALL.map(line))
}

pub fn render(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let Some(page) = shell.sheets.open.as_ref().map(|open| open.page) else {
        return div().into_any_element();
    };
    if page == Page::Talk {
        talk::settle(shell, window, cx);
    }
    let named = viewport_width(window) >= WITH_NAMES;
    let shell = &*shell;
    let Some(open) = shell.sheets.open.as_ref() else {
        return div().into_any_element();
    };
    let body = match page {
        Page::Talk => talk::render(shell, open, cx),
        Page::Overview => scrolled(page, overview::render(shell, open, cx)),
        Page::Memory => scrolled(page, memory::render(open, cx)),
        Page::Pulls => scrolled(page, pulls::render(open, cx)),
        Page::Planned => scrolled(page, planned::render(shell, open, cx)),
    };
    let content = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .children(open.leaving.then(|| unsaved(cx)))
        .children(problem(&shell.store, cx))
        .child(zones::turning("sheet-page", page, theme::SURFACE, body));
    let panel = modal_panel(WIDTH)
        .p_0()
        .gap_0()
        .h(px(HEIGHT))
        .max_h(relative(0.92))
        .child(head(shell, open, named, cx))
        .child(
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .child(menu(open, named, cx))
                .child(content),
        );
    modal(LAYER, panel)
}

/// A page that scrolls, with its margins.
fn scrolled(page: Page, content: Div) -> AnyElement {
    div()
        .id(SharedString::from(format!("sheet-page-{}", page.name())))
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .child(
            content
                .flex()
                .flex_col()
                .gap(px(26.))
                .px(px(28.))
                .py(px(22.)),
        )
        .into_any_element()
}

/// A page that is not read yet.
fn loading() -> Div {
    div().child(muted(tr("ui.sheet.loading")))
}

/// Why the service did not take what was typed, for the field itself.
fn words_of(error: ClientError) -> String {
    error.to_string()
}

fn new_task_in(
    shell: &mut Shell,
    project: ProjectId,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let there = project.clone();
    if shell.hand_over(cx, move |main, window, cx| {
        new_task_in(main, there, window, cx)
    }) {
        return;
    }
    new_task::open(shell, window, cx);
    shell.new_task.link_to(vec![project].into());
}
