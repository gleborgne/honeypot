//! Building blocks shared by the agent and orchestration editors: the open file and its
//! problems, the conflict and unsaved-changes banners, the "new" and "delete" dialogs, and the
//! demo states of `--screen`.
//!
//! Icons come from `components/icons.rs`; the "Editor / YAML" switch, the YAML editor and its
//! diagnostics from `view_switch.rs`.

use std::sync::Mutex;

use gpui_kit::component::input::{EditorState, Input, InputEvent, InputState, Position};
use gpui_kit::*;
use honeypot_core::ProjectId;

use crate::app::Shell;
use crate::catalog_draft::LocalProblem;
use crate::client::config::{
    ConfigDiagnostic, ConfigScope, DiagnosticSeverity, TaskUse, UsedBy, UsedByKind,
};
use crate::components::*;
use crate::i18n::{tr, trf};
use crate::theme::{self, c};
pub use crate::view_switch::{ViewMode, view_switch};
use crate::view_switch::{show_diagnostics, yaml_editor};
use crate::viewmodel::TagKind;

// ---------------------------------------------------------------- demo states

static DEMO: Mutex<Option<String>> = Mutex::new(None);

/// The `--screen` name of the mock demo (`agents-conflict`, `orch-invalid`…).
pub fn set_demo(screen: Option<String>) {
    *DEMO.lock().unwrap_or_else(|e| e.into_inner()) = screen;
}

/// The demo state asked for, once: the screen applies it the first time it opens.
pub fn take_demo(prefix: &str) -> Option<String> {
    let mut demo = DEMO.lock().unwrap_or_else(|e| e.into_inner());
    if demo.as_deref().is_some_and(|d| d.starts_with(prefix)) {
        demo.take()
    } else {
        None
    }
}

// ---------------------------------------------------------------- the editor's parts

/// A problem of the draft, from the service or from the app's own parser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub message: String,
    /// 1-based.
    pub line: Option<u32>,
    pub column: Option<u32>,
    pub warning: bool,
}

impl Problem {
    pub fn local(p: &LocalProblem) -> Self {
        Self {
            message: p.message.clone(),
            line: p.line,
            column: p.column,
            warning: false,
        }
    }

    pub fn from_service(d: &ConfigDiagnostic) -> Self {
        Self {
            message: d.text(),
            line: d.line,
            column: d.column,
            warning: d.severity == DiagnosticSeverity::Warning,
        }
    }
}

/// Puts the problems on the lines of the YAML editor (the shared [`show_diagnostics`]).
pub fn show_squiggles(editor: &Entity<EditorState>, problems: &[Problem], cx: &mut Context<Shell>) {
    let diagnostics: Vec<ConfigDiagnostic> = problems
        .iter()
        .map(|p| ConfigDiagnostic {
            severity: if p.warning {
                DiagnosticSeverity::Warning
            } else {
                DiagnosticSeverity::Error
            },
            key: String::new(),
            args: Default::default(),
            message: p.message.clone(),
            path: Default::default(),
            line: p.line,
            column: p.column,
        })
        .collect();
    show_diagnostics(editor, &diagnostics, cx);
}

/// The list of problems. A problem with a line moves the YAML editor's cursor there.
pub fn problem_list(
    id: &'static str,
    problems: &[Problem],
    on_line: impl Fn(&mut Shell, u32, u32, &mut Window, &mut Context<Shell>) + Clone + 'static,
    cx: &mut Context<Shell>,
) -> Div {
    let mut list = div().flex().flex_col().gap_1();
    for (ix, p) in problems.iter().enumerate() {
        let color = if p.warning {
            theme::ACCENT_TEXT_ON_SOFT
        } else {
            theme::DANGER
        };
        let mut row = div()
            .id(SharedString::from(format!("{id}-{ix}")))
            .flex()
            .items_start()
            .gap_2()
            .px_2()
            .py_1()
            .rounded(theme::radius_small())
            .text_size(px(theme::TEXT_SECONDARY))
            .child(div().pt(px(2.)).child(icon_colored(
                if p.warning {
                    AppIcon::Failure
                } else {
                    AppIcon::CircleAlert
                },
                ICON_SMALL,
                color,
            )));
        if let Some(line) = p.line {
            let column = p.column.unwrap_or(1);
            let on_line = on_line.clone();
            row = row
                .cursor_pointer()
                .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
                .on_click(
                    cx.listener(move |this, _, window, cx| on_line(this, line, column, window, cx)),
                )
                .child(
                    div()
                        .flex_none()
                        .font_family(theme::MONO)
                        .text_color(c(theme::LINK))
                        .child(trf(
                            "ui.catalog.problem.line",
                            &[("line", line.to_string())],
                        )),
                );
        }
        row = row.child(
            div()
                .flex_1()
                .min_w_0()
                .text_color(c(theme::TEXT))
                .child(p.message.clone()),
        );
        list = list.child(row);
    }
    list
}

/// A banner across the editor: an icon, a title, a sentence, and its buttons.
pub fn banner(
    glyph: AppIcon,
    tone: u32,
    bg: u32,
    title: SharedString,
    body: SharedString,
    actions: Vec<AnyElement>,
) -> Div {
    div()
        .flex()
        .items_start()
        .gap_3()
        .p_3()
        .rounded(theme::radius())
        .bg(c(bg))
        .border_1()
        .border_color(c(tone))
        .child(div().pt(px(2.)).child(icon_colored(glyph, ICON, tone)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                .child(
                    div()
                        .text_size(px(theme::TEXT_SECONDARY))
                        .text_color(c(theme::TEXT_STRONG_MUTED))
                        .child(body),
                )
                .child(div().flex().flex_wrap().gap_2().pt_1().children(actions)),
        )
}

/// One quiet line under the tabs (what the form cannot show, comments rewritten…).
pub fn quiet_line(text: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_center()
        .gap_1p5()
        .text_size(px(theme::TEXT_META))
        .text_color(c(theme::TEXT_SUBTLE))
        .child(icon(AppIcon::Info, ICON_SMALL))
        .child(text.into())
}

/// Where a file lives, in words: "Root folder" or "Project honeypot".
pub fn location_label(project: Option<&ProjectId>) -> SharedString {
    match project {
        None => tr("ui.catalog.location.root"),
        Some(p) => trf("ui.catalog.location.project", &[("project", p.to_string())]),
    }
}

pub fn scope_label(scope: ConfigScope, project: Option<&ProjectId>) -> SharedString {
    match scope {
        ConfigScope::Root => tr("ui.catalog.location.root"),
        ConfigScope::Project => location_label(project),
    }
}

/// The last two parts of a path: `agents/dev.yaml`.
pub fn short_path(path: &std::path::Path) -> String {
    let parts: Vec<String> = path
        .components()
        .rev()
        .take(2)
        .map(|p| p.as_os_str().to_string_lossy().into_owned())
        .collect();
    parts.into_iter().rev().collect::<Vec<_>>().join("/")
}

pub fn used_by_name(u: &UsedBy) -> String {
    let kind = match u.kind {
        UsedByKind::Orchestration => tr("ui.catalog.used_by.orchestration"),
        UsedByKind::Agent => tr("ui.catalog.used_by.agent"),
        UsedByKind::Project => tr("ui.catalog.used_by.project"),
    };
    match &u.project {
        Some(p) if u.kind != UsedByKind::Project => format!("{kind} {} ({p})", u.name),
        _ => format!("{kind} {}", u.name),
    }
}

/// A labelled field of a form, with an optional hint under it.
pub fn field(label: SharedString, hint: Option<SharedString>, control: impl IntoElement) -> Div {
    let mut f = div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_size(px(theme::TEXT_SECONDARY))
                .font_weight(FontWeight::MEDIUM)
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(label),
        )
        .child(control);
    if let Some(hint) = hint {
        f = f.child(
            div()
                .text_size(px(theme::TEXT_META))
                .text_color(c(theme::TEXT_SUBTLE))
                .child(hint),
        );
    }
    f
}

/// A centered dialog over the screen.
pub fn dialog(id: &'static str, width: f32, panel: Div) -> AnyElement {
    div()
        .id(id)
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(theme::scrim())
        .occlude()
        .child(
            card()
                .w(px(width))
                .max_w(relative(0.92))
                .p_5()
                .gap_4()
                .rounded(theme::radius_section())
                .shadow_lg()
                .child(panel),
        )
        .into_any_element()
}

/// The title row of a dialog with its "close" icon button; `on_close` runs unless `busy`.
pub fn dialog_header(
    id: &'static str,
    title: impl Into<SharedString>,
    busy: bool,
    on_close: fn(&mut Shell),
    cx: &mut Context<Shell>,
) -> Div {
    let close = dialog_close(id, !busy);
    let close = if busy {
        close
    } else {
        close.on_click(cx.listener(move |this, _, _, cx| {
            on_close(this);
            cx.notify();
        }))
    };
    dialog_title(title, close)
}

// ---------------------------------------------------------------- new and delete dialogs

/// Where the new file comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewSource {
    Template(String),
    /// A copy of this file (seen from the current project).
    Copy(String),
}

/// "New agent" / "New orchestration".
pub struct NewDialog {
    pub name: Entity<InputState>,
    pub source: NewSource,
    /// Where the file is written: the root folder, or the current project.
    pub location: Option<ProjectId>,
    /// Agent of the orchestration template's steps.
    pub agent: Option<String>,
    pub error: Option<String>,
    pub busy: bool,
}

impl NewDialog {
    pub fn new(
        source: NewSource,
        location: Option<ProjectId>,
        placeholder: SharedString,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        cx.subscribe_in(
            &name,
            window,
            |_: &mut Shell,
             _,
             event: &gpui_kit::component::input::InputEvent,
             _,
             cx: &mut Context<Shell>| {
                if matches!(event, gpui_kit::component::input::InputEvent::Change) {
                    cx.notify();
                }
            },
        )
        .detach();
        Self {
            name,
            source,
            location,
            agent: None,
            error: None,
            busy: false,
        }
    }

    pub fn name_value(&self, cx: &App) -> String {
        self.name.read(cx).value().trim().to_owned()
    }

    /// Why the name cannot be used, in words (`None`: it can).
    pub fn name_problem(&self, taken: &[(Option<ProjectId>, String)], cx: &App) -> Option<String> {
        let name = self.name_value(cx);
        if name.is_empty() {
            return Some(tr("ui.catalog.new.name_required").to_string());
        }
        if !crate::catalog_draft::is_valid_name(&name) {
            return Some(tr("ui.catalog.new.name_invalid").to_string());
        }
        if taken
            .iter()
            .any(|(loc, n)| *n == name && *loc == self.location)
        {
            return Some(
                trf(
                    "ui.catalog.new.name_taken",
                    &[(
                        "location",
                        location_label(self.location.as_ref()).to_string(),
                    )],
                )
                .to_string(),
            );
        }
        None
    }
}

/// The name input of the "new" dialog, red when the name is refused.
pub fn name_input(dialog: &NewDialog, problem: Option<&String>) -> Div {
    let mut wrap = div().child(Input::new(&dialog.name));
    if problem.is_some() {
        wrap = wrap
            .rounded(theme::radius_small())
            .border_1()
            .border_color(c(theme::DANGER));
    }
    wrap
}

/// "Delete this file?": what uses it, and the explicit acknowledgement before a forced delete.
pub struct DeleteDialog {
    pub name: String,
    /// Where the file lives.
    pub location: Option<ProjectId>,
    pub used_by: Vec<UsedBy>,
    /// "I understand that these files will no longer work".
    pub acknowledged: bool,
    pub busy: bool,
}

/// The body of the delete dialog (the screen adds its buttons).
pub fn delete_body(
    d: &DeleteDialog,
    title_key: &str,
    on_close: fn(&mut Shell),
    on_ack: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    cx: &mut Context<Shell>,
) -> Div {
    let header = dialog_header(
        "catalog-delete-close",
        trf(title_key, &[("name", d.name.clone())]),
        d.busy,
        on_close,
        cx,
    );
    let mut body = div()
        .flex()
        .flex_col()
        .gap_3()
        .child(header)
        .child(div().child(trf(
            "ui.catalog.delete.explain",
            &[("location", location_label(d.location.as_ref()).to_string())],
        )));
    if d.used_by.is_empty() {
        body = body.child(muted(tr("ui.catalog.delete.unused")));
        return body;
    }
    let mut users = div().flex().flex_col().gap_1().pl_2();
    for u in &d.used_by {
        users = users.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(icon_colored(
                    AppIcon::Workflow,
                    ICON_SMALL,
                    theme::TEXT_SUBTLE,
                ))
                .child(used_by_name(u)),
        );
    }
    let ack = d.acknowledged;
    body.child(
        div()
            .text_color(c(theme::DANGER))
            .font_weight(FontWeight::MEDIUM)
            .child(tr("ui.catalog.delete.in_use")),
    )
    .child(users)
    .child(
        div()
            .id("catalog-delete-ack")
            .flex()
            .items_center()
            .gap_2()
            .cursor_pointer()
            .role(Role::CheckBox)
            .on_click(cx.listener(move |this, _, window, cx| on_ack(this, window, cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(16.))
                    .flex_none()
                    .rounded(px(3.))
                    .border_1()
                    .border_color(c(if ack {
                        theme::DANGER
                    } else {
                        theme::BORDER_STRONG
                    }))
                    .bg(c(if ack { theme::DANGER } else { theme::SURFACE }))
                    .text_color(c(theme::SURFACE))
                    .children(ack.then(|| icon(AppIcon::CircleCheck, 12.))),
            )
            .child(tr("ui.catalog.delete.ack")),
    )
}

// ---------------------------------------------------------------- the open file

/// The file open in an editor: what was read, the YAML view's text, and the save state. The
/// screen adds its form next to it.
pub struct Doc {
    pub name: String,
    /// Project the file lives in (`None`: the root folder). Saves and deletes go there.
    pub location: Option<ProjectId>,
    pub scope: ConfigScope,
    pub path: std::path::PathBuf,
    pub hash: String,
    /// The text as read: the YAML view is "changed" when it differs.
    pub base_text: String,
    pub yaml: Entity<EditorState>,
    pub view: ViewMode,
    pub used_by: Vec<UsedBy>,
    /// The open tasks that run the file (orchestrations).
    pub tasks: Vec<TaskUse>,
    pub problems: Vec<Problem>,
    /// The file changed since it was read (`Some(None)`: it is gone).
    pub conflict: Option<Option<String>>,
    pub saving: bool,
    /// Shown next to Save until the next edit.
    pub saved: bool,
    /// Bumped by every edit of the YAML view: a late check of an older text is dropped.
    pub generation: u64,
}

pub struct DocSource {
    pub name: String,
    pub location: Option<ProjectId>,
    pub scope: ConfigScope,
    pub path: std::path::PathBuf,
    pub hash: String,
    pub text: String,
    pub used_by: Vec<UsedBy>,
    pub tasks: Vec<TaskUse>,
}

impl Doc {
    /// `on_change` runs after each edit of the YAML view.
    pub fn new(
        source: DocSource,
        on_change: fn(&mut Shell, &mut Window, &mut Context<Shell>),
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) -> Self {
        let text = source.text.clone();
        let yaml = yaml_editor(window, cx);
        yaml.update(cx, |state, cx| state.set_value(text, window, cx));
        cx.subscribe_in(
            &yaml,
            window,
            move |shell: &mut Shell, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    on_change(shell, window, cx);
                }
            },
        )
        .detach();
        Self {
            name: source.name,
            location: source.location,
            scope: source.scope,
            path: source.path,
            hash: source.hash,
            base_text: source.text,
            yaml,
            view: ViewMode::Form,
            used_by: source.used_by,
            tasks: source.tasks,
            problems: Vec::new(),
            conflict: None,
            saving: false,
            saved: false,
            generation: 0,
        }
    }

    pub fn text(&self, cx: &App) -> String {
        self.yaml.read(cx).value().to_string()
    }

    /// Replaces the YAML view's text (no change event).
    pub fn set_text(&self, text: String, window: &mut Window, cx: &mut App) {
        self.yaml
            .update(cx, |state, cx| state.set_value(text, window, cx));
    }

    /// The file as read again (after a save, or "reload"): it becomes the new base.
    pub fn reset(&mut self, source: DocSource, window: &mut Window, cx: &mut App) {
        self.set_text(source.text.clone(), window, cx);
        self.hash = source.hash;
        self.base_text = source.text;
        self.used_by = source.used_by;
        self.tasks = source.tasks;
        self.path = source.path;
        self.scope = source.scope;
        self.location = source.location;
        self.problems.clear();
        self.conflict = None;
        self.saving = false;
        self.generation += 1;
    }

    /// Moves the YAML view's cursor to a 1-based line and column, and shows that view.
    pub fn go_to(&mut self, line: u32, column: u32, window: &mut Window, cx: &mut App) {
        self.view = ViewMode::Yaml;
        let position = Position::new(line.saturating_sub(1), column.saturating_sub(1));
        self.yaml.update(cx, |state, cx| {
            state.set_cursor_position(position, window, cx)
        });
    }
}

/// Runs a client call off the UI thread; `done` also gets the failures (as `None`, the error
/// already in the banner), so a "saving…" state always ends.
pub fn call_soft<T: Send + 'static>(
    shell: &mut Shell,
    window: &mut Window,
    cx: &mut Context<Shell>,
    job: impl FnOnce(&dyn crate::client::ServiceClient) -> crate::client::ClientResult<T>
    + Send
    + 'static,
    done: impl FnOnce(&mut Shell, Option<T>, &mut Window, &mut Context<Shell>) + 'static,
) {
    shell.call(
        window,
        cx,
        move |client| Ok(job(client)),
        move |shell, result, window, cx| {
            let value = shell.store.keep(result);
            done(shell, value, window, cx);
        },
    );
}

/// Product name of a harness (not translated).
pub fn harness_label(harness: &str) -> SharedString {
    match harness {
        "claude" => "Claude Code".into(),
        "codex" => "Codex".into(),
        "antigravity" => "Antigravity".into(),
        "opencode" => "OpenCode".into(),
        "pi" => "Pi".into(),
        other => other.to_owned().into(),
    }
}

/// Whether the harness can run on this machine, as a tag (`None`: not checked).
pub fn harness_health_tag(harness: &str, health: &[crate::client::HarnessHealth]) -> Option<Div> {
    let h = health.iter().find(|h| h.harness == harness)?;
    let (text, kind) = if !h.installed {
        (
            trf(
                "ui.global.health.missing",
                &[("program", h.program.clone())],
            ),
            TagKind::Bad,
        )
    } else {
        match h.logged_in {
            Some(true) => (tr("ui.global.health.ready"), TagKind::Ok),
            Some(false) => (tr("ui.global.health.logged_out"), TagKind::Wait),
            None => (tr("ui.global.health.unknown_login"), TagKind::Info),
        }
    };
    Some(tag(text, kind))
}

/// Header line of an open file: where it lives, the file, and what uses it.
pub fn doc_meta(doc: &Doc) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .text_size(px(theme::TEXT_META))
        .text_color(c(theme::TEXT_SUBTLE))
        .child(tag(
            scope_label(doc.scope, doc.location.as_ref()),
            TagKind::Info,
        ))
        .child(div().font_family(theme::MONO).child(short_path(&doc.path)))
}

/// The status next to Save: problems to fix first, else unsaved changes, else "Saved".
pub fn save_status(dirty: bool, saved: bool, problems: usize) -> Option<Div> {
    let line = || {
        div()
            .flex()
            .items_center()
            .gap_1p5()
            .text_size(px(theme::TEXT_SECONDARY))
    };
    if problems > 0 {
        return Some(
            line()
                .text_color(c(theme::DANGER))
                .child(icon(AppIcon::CircleAlert, ICON_SMALL))
                .child(trf(
                    "ui.catalog.problems_count",
                    &[("n", problems.to_string())],
                )),
        );
    }
    if dirty {
        return Some(
            line()
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(
                    div()
                        .flex_none()
                        .size(px(7.))
                        .rounded_full()
                        .bg(c(theme::ACCENT)),
                )
                .child(tr("ui.catalog.unsaved")),
        );
    }
    saved.then(saved_note)
}

/// The pinned top of an editor: who the file is (badge, name, place, users) on the left, the
/// file actions and the save bar on the right. It stays in view while the form scrolls, so
/// Save is never below the fold.
pub fn editor_head(
    badge: Div,
    name: String,
    meta: Div,
    used_by: Div,
    file_actions: Div,
    save_bar: Div,
    max_w: f32,
) -> Div {
    div()
        .flex_none()
        .w_full()
        .flex()
        .justify_center()
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(
            div()
                .w_full()
                .max_w(px(max_w))
                .px_6()
                .pt_5()
                .pb_3()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_1p5()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .min_w_0()
                                        .child(badge)
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(px(22.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(name),
                                        ),
                                )
                                .child(meta),
                        )
                        .child(file_actions.flex_none()),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_3()
                        .child(div().flex_1().min_w_0().child(used_by))
                        .child(save_bar.flex_none()),
                ),
        )
}

/// An editor: the pinned head over the scrolling page.
pub fn editor_frame(id: &'static str, head: Div, page: Div) -> AnyElement {
    div()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .flex_col()
        .child(head)
        .child(div().flex_1().min_h_0().child(page_scroller(id, page)))
        .into_any_element()
}

/// "Used by": one chip per file. `label` is the catalogue key of the label (its gender
/// follows the kind of file in French).
pub fn used_by_row(label: &str, used_by: &[UsedBy], tasks: &[TaskUse]) -> Div {
    let mut row = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_1p5()
        .text_size(px(theme::TEXT_META))
        .child(div().text_color(c(theme::TEXT_SUBTLE)).child(tr(label)));
    if used_by.is_empty() && tasks.is_empty() {
        return row.child(
            div()
                .text_color(c(theme::TEXT_SUBTLE))
                .child(tr("ui.catalog.used_by.none")),
        );
    }
    for u in used_by {
        row = row.child(chip(
            used_by_name(u),
            theme::SURFACE_MUTED,
            theme::TEXT_STRONG_MUTED,
            None,
        ));
    }
    // A few tasks by name, the rest as a count: the head stays short.
    const SHOWN: usize = 3;
    for t in tasks.iter().take(SHOWN) {
        row = row.child(chip(
            trf(
                "ui.catalog.used_by.task",
                &[("title", t.title.clone()), ("project", t.project.to_string())],
            )
            .to_string(),
            theme::SURFACE_MUTED,
            theme::TEXT_STRONG_MUTED,
            None,
        ));
    }
    if tasks.len() > SHOWN {
        row = row.child(
            div()
                .text_color(c(theme::TEXT_SUBTLE))
                .child(trf(
                    "ui.catalog.used_by.more_tasks",
                    &[("n", (tasks.len() - SHOWN).to_string())],
                )),
        );
    }
    row
}

/// The Save button with its states: nothing to save, saving, saved, blocked by an error.
pub fn save_button(
    id: &'static str,
    dirty: bool,
    saving: bool,
    blocked: bool,
) -> (Stateful<Div>, bool) {
    if saving {
        return (
            disabled(button(id, tr("ui.catalog.saving"), BtnKind::Primary)),
            false,
        );
    }
    let usable = dirty && !blocked;
    let b = button(id, tr("ui.common.save"), BtnKind::Primary);
    if usable {
        (b, true)
    } else {
        (disabled(b), false)
    }
}

/// "Saved" next to the Save button.
pub fn saved_note() -> Div {
    div()
        .flex()
        .items_center()
        .gap_1()
        .text_size(px(theme::TEXT_SECONDARY))
        .text_color(c(theme::SUCCESS_TEXT))
        .child(icon(AppIcon::CircleCheck, ICON_SMALL))
        .child(tr("ui.catalog.saved"))
}

/// A chip that can be picked, with an optional icon.
pub fn pick(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
) -> Stateful<Div> {
    choice(id, label, selected)
}

/// A section of a form: a title and its fields.
pub fn form_section(title: SharedString, body: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .rounded(theme::radius())
        .border_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE))
        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
        .child(body)
}

/// A red line under a field.
pub fn field_error(text: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_start()
        .gap_1()
        .text_size(px(theme::TEXT_META))
        .text_color(c(theme::DANGER))
        .child(
            div()
                .flex_none()
                .pt(px(2.))
                .child(icon(AppIcon::CircleAlert, 12.)),
        )
        .child(div().flex_1().min_w_0().child(text.into()))
}

/// A one-line text input with a value, redrawing the screen on every change.
pub fn text_input(
    value: &str,
    placeholder: SharedString,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Entity<InputState> {
    let value = value.to_owned();
    let input = cx.new(|cx| {
        let mut state = InputState::new(window, cx).placeholder(placeholder);
        state.set_value(value, window, cx);
        state
    });
    cx.subscribe_in(
        &input,
        window,
        |_: &mut Shell, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        },
    )
    .detach();
    input
}

/// The list of chips the screen shows a long text as, the conflict banner of both editors.
pub fn conflict_banner(
    gone: bool,
    on_reload: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    on_overwrite: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    cx: &mut Context<Shell>,
) -> Div {
    let (title, body, overwrite) = if gone {
        (
            tr("ui.catalog.conflict.gone_title"),
            tr("ui.catalog.conflict.gone_body"),
            tr("ui.catalog.conflict.recreate"),
        )
    } else {
        (
            tr("ui.catalog.conflict.title"),
            tr("ui.catalog.conflict.body"),
            tr("ui.catalog.conflict.overwrite"),
        )
    };
    banner(
        AppIcon::Failure,
        theme::DANGER,
        theme::DANGER_BG,
        title,
        body,
        vec![
            button(
                "catalog-conflict-reload",
                tr("ui.catalog.conflict.reload"),
                BtnKind::Secondary,
            )
            .on_click(cx.listener(move |this, _, window, cx| on_reload(this, window, cx)))
            .into_any_element(),
            button("catalog-conflict-overwrite", overwrite, BtnKind::Danger)
                .on_click(cx.listener(move |this, _, window, cx| on_overwrite(this, window, cx)))
                .into_any_element(),
        ],
    )
}

/// What waits behind the unsaved-changes banner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pending {
    /// Open this file instead.
    Open(String),
    /// Drop the changes of the open file.
    Discard,
    /// Open the "new" dialog.
    New,
}

pub fn pending_banner(
    name: &str,
    pending: &Pending,
    on_discard: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    on_keep: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    cx: &mut Context<Shell>,
) -> Div {
    let go = match pending {
        Pending::Open(_) | Pending::New => tr("ui.catalog.guard.discard_go"),
        Pending::Discard => tr("ui.catalog.guard.discard"),
    };
    banner(
        AppIcon::Failure,
        theme::ACCENT,
        0xFFF8E8,
        trf("ui.catalog.guard.title", &[("name", name.to_owned())]),
        tr("ui.catalog.guard.body"),
        vec![
            button(
                "catalog-guard-keep",
                tr("ui.catalog.guard.keep"),
                BtnKind::Secondary,
            )
            .on_click(cx.listener(move |this, _, window, cx| on_keep(this, window, cx)))
            .into_any_element(),
            button("catalog-guard-discard", go, BtnKind::Danger)
                .on_click(cx.listener(move |this, _, window, cx| on_discard(this, window, cx)))
                .into_any_element(),
        ],
    )
}

/// The left column: a title, a "new" icon button, and the rows.
pub fn list_column(
    id: &'static str,
    title: SharedString,
    new_label: SharedString,
    on_new: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    rows: Vec<AnyElement>,
    empty: Option<AnyElement>,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_col()
        .gap_1()
        .w(relative(0.2))
        .min_w(px(260.))
        .max_w(px(380.))
        .flex_none()
        .p_3()
        .border_r_1()
        .border_color(c(theme::BORDER))
        .overflow_y_scroll()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .pl_2()
                .pb_1()
                .child(section_label(title))
                .child(
                    icon_button(
                        SharedString::from(format!("{id}-new")),
                        AppIcon::Plus,
                        new_label,
                        IconBtnKind::Ghost,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| on_new(this, window, cx))),
                ),
        )
        .children(rows)
        .children(empty)
}

/// One row of the left column.
pub fn list_row(
    id: SharedString,
    title: String,
    subtitle: String,
    tags: Vec<Div>,
    selected: bool,
    dirty: bool,
) -> Stateful<Div> {
    let mut head = div().flex().items_center().gap_2().min_w_0().child(
        div()
            .min_w_0()
            .flex_shrink(1.)
            .truncate()
            .font_weight(FontWeight::MEDIUM)
            .child(title),
    );
    if dirty {
        head = head.child(
            div()
                .flex_none()
                .size(px(7.))
                .rounded_full()
                .bg(c(theme::ACCENT)),
        );
    }
    head = head.children(tags);
    let mut row = focusable(div().id(id))
        .flex()
        .flex_col()
        .gap_0p5()
        .px_2()
        .py(px(7.))
        .rounded(theme::radius_small())
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .cursor_pointer()
        .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
        .child(head)
        .child(
            div()
                .text_size(px(theme::TEXT_META))
                .text_color(c(theme::TEXT_SUBTLE))
                .truncate()
                .child(subtitle),
        );
    if selected {
        row = row.bg(c(theme::SURFACE)).border_color(c(theme::BORDER));
    }
    row
}

/// The scrolling right side: the page is centered and keeps its width.
pub fn page_scroller(id: &'static str, page: Div) -> AnyElement {
    div()
        .id(id)
        .flex_1()
        .min_w_0()
        .h_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .child(page.flex_none())
        .into_any_element()
}

#[cfg(test)]
mod tests {
    #[test]
    fn short_paths_keep_the_folder_and_the_file() {
        let p = std::path::Path::new("/home/me/HoneyPot/agents/dev.yaml");
        assert_eq!(super::short_path(p), "agents/dev.yaml");
    }
}
