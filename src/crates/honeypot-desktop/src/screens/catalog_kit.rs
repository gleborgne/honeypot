//! Building blocks shared by the agent and orchestration editors: icons and icon buttons, the
//! "Editor / YAML" tabs, the problem list, the conflict and unsaved-changes banners, the
//! "new" and "delete" dialogs, and the demo states of `--screen`.
//!
//! The icon helpers mirror the app-wide icon component (`components/icons.rs`, batch I) with
//! the same names and signatures, so the screens switch to it by changing one `use` line.

use std::sync::Mutex;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::input::{EditorState, Input, InputEvent, InputState, Position};
use gpui_kit::*;
use honeypot_core::ProjectId;

use crate::app::Shell;
use crate::catalog_draft::LocalProblem;
use crate::client::config::{
    ConfigDiagnostic, ConfigScope, DiagnosticSeverity, UsedBy, UsedByKind,
};
use crate::components::*;
use crate::i18n::{tr, trf};
use crate::theme::{self, c};
use crate::viewmodel::TagKind;

// ---------------------------------------------------------------- icons

/// Icon next to body text, and inside an icon button.
pub const ICON: f32 = 16.0;
/// Icon in a chip or a meta line.
pub const ICON_SMALL: f32 = 14.0;
/// Icon of an empty state.
pub const ICON_EMPTY: f32 = 28.0;
/// Side of an icon button.
pub const ICON_BUTTON: f32 = 28.0;

macro_rules! app_icons {
    ($($variant:ident => $lucide:ident),* $(,)?) => {
        gpui_kit::assets::icon_assets!(CatalogIcons, [$($lucide),*]);

        /// An icon of the editors, named by what it means here.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum AppIcon {
            $($variant),*
        }

        impl AppIcon {
            #[cfg(test)]
            pub const ALL: &'static [AppIcon] = &[$(AppIcon::$variant),*];

            /// The Lucide icon drawn.
            pub fn name(self) -> IconName {
                match self {
                    $(AppIcon::$variant => IconName::$lucide),*
                }
            }
        }
    };
}

app_icons! {
    Plus => Plus,
    Trash => Trash,
    Duplicate => CopyPlus,
    OpenTask => SquareArrowOutUpRight,
    Undo => Undo2,
    Form => SlidersHorizontal,
    FileCode => FileCode,
    ArrowUp => ArrowUp,
    ArrowDown => ArrowDown,
    Failure => TriangleAlert,
    CircleAlert => CircleAlert,
    CircleCheck => CircleCheck,
    Info => Info,
    Agent => Bot,
    Supervised => Users,
    HumanGate => Hand,
    Action => Cog,
    Loop => Repeat,
    Workflow => Workflow,
}

/// An icon of `size` pixels, in the text color of its parent unless the caller sets one.
pub fn icon(name: AppIcon, size: f32) -> Icon {
    // The SVG travels with the icon: nothing to register in the app's asset source.
    let bytes = CatalogIcons.load(&name.name().path()).ok().flatten();
    match bytes {
        Some(bytes) => Icon::default().data(&bytes),
        None => Icon::empty(),
    }
    .size(px(size))
}

pub fn icon_colored(name: AppIcon, size: f32, color: u32) -> Icon {
    icon(name, size).text_color(c(color))
}

/// How an icon button looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconBtnKind {
    /// Grey icon, darker on hover.
    Ghost,
    /// Grey icon that turns red on hover: the action removes something.
    Danger,
}

/// The dark label shown when the pointer rests on an icon button.
pub struct TooltipView {
    text: SharedString,
}

impl Render for TooltipView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().pl(px(10.)).pt(px(16.)).child(
            div()
                .px(px(8.))
                .py(px(4.))
                .rounded(theme::radius_small())
                .bg(c(theme::TEXT))
                .text_color(c(theme::SURFACE))
                .font_family(theme::SANS)
                .text_size(px(theme::TEXT_META))
                .font_weight(FontWeight::MEDIUM)
                .whitespace_nowrap()
                .shadow_md()
                .child(self.text.clone()),
        )
    }
}

pub fn with_tooltip(element: Stateful<Div>, text: SharedString) -> Stateful<Div> {
    element.tooltip(move |_, cx| {
        let text = text.clone();
        cx.new(|_| TooltipView { text }).into()
    })
}

fn icon_button_base(id: impl Into<ElementId>, name: AppIcon, label: SharedString) -> Stateful<Div> {
    let base = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(ICON_BUTTON))
        .rounded(theme::radius_small())
        .role(Role::Button)
        .aria_label(label.clone())
        .child(icon(name, ICON));
    with_tooltip(base, label)
}

/// A square button that only shows an icon. `label` is its tooltip and accessible name.
pub fn icon_button(
    id: impl Into<ElementId>,
    name: AppIcon,
    label: impl Into<SharedString>,
    kind: IconBtnKind,
) -> Stateful<Div> {
    let base = icon_button_base(id, name, label.into())
        .text_color(c(theme::TEXT_SUBTLE))
        .cursor_pointer();
    match kind {
        IconBtnKind::Ghost => {
            base.hover(|s| s.bg(c(theme::SURFACE_MUTED)).text_color(c(theme::TEXT)))
        }
        IconBtnKind::Danger => {
            base.hover(|s| s.bg(c(theme::DANGER_BG)).text_color(c(theme::DANGER)))
        }
    }
}

/// An icon button that cannot be used now; its tooltip says why.
pub fn icon_button_disabled(
    id: impl Into<ElementId>,
    name: AppIcon,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    icon_button_base(id, name, label.into())
        .text_color(c(theme::BORDER_STRONG))
        .cursor_default()
}

/// A round colored badge with an icon (step kinds).
pub fn icon_badge(name: AppIcon, bg: u32, fg: u32) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(24.))
        .rounded_full()
        .bg(c(bg))
        .text_color(c(fg))
        .child(icon(name, ICON_SMALL))
}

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

/// The two views of one file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocView {
    Form,
    Yaml,
}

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
            message: d.message.clone(),
            line: d.line,
            column: d.column,
            warning: d.severity == DiagnosticSeverity::Warning,
        }
    }
}

/// Puts the problems under the text of the YAML editor (wavy underline on their line).
pub fn show_squiggles(editor: &Entity<EditorState>, problems: &[Problem], cx: &mut App) {
    use gpui_kit::base::input::{Diagnostic, DiagnosticSeverity as Severity};

    editor.update(cx, |state, cx| {
        let text = state.text().clone();
        let lines = text.to_string();
        if let Some(set) = state.diagnostics_mut() {
            set.reset(&text);
            for p in problems {
                let Some(line) = p.line else { continue };
                let row = line.saturating_sub(1);
                let len = lines
                    .lines()
                    .nth(row as usize)
                    .map_or(1, |l| l.chars().count().max(1)) as u32;
                let start = p.column.map_or(0, |col| col.saturating_sub(1)).min(len);
                let severity = if p.warning {
                    Severity::Warning
                } else {
                    Severity::Error
                };
                set.push(
                    Diagnostic::new(
                        Position::new(row, start)..Position::new(row, len),
                        p.message.clone(),
                    )
                    .with_severity(severity),
                );
            }
        }
        cx.notify();
    });
}

/// The "Editor / YAML" tab bar. `on_switch(view)` is called when the other tab is clicked.
pub fn view_tabs(
    id: &'static str,
    view: DocView,
    on_switch: impl Fn(&mut Shell, DocView, &mut Window, &mut Context<Shell>) + Clone + 'static,
    cx: &mut Context<Shell>,
) -> Div {
    let tab_of = |which: DocView, label: SharedString, glyph: AppIcon, cx: &mut Context<Shell>| {
        let selected = view == which;
        let on_switch = on_switch.clone();
        let base = div()
            .id(SharedString::from(format!("{id}-{which:?}")))
            .flex()
            .items_center()
            .gap_1p5()
            .px(px(12.))
            .py(px(8.))
            .text_size(px(theme::TEXT_SECONDARY))
            .font_weight(FontWeight::MEDIUM)
            .border_b_2()
            .role(Role::Tab)
            .child(icon(glyph, ICON_SMALL))
            .child(label);
        if selected {
            base.text_color(c(theme::TEXT))
                .border_color(c(theme::ACCENT))
        } else {
            base.text_color(c(theme::TEXT_SUBTLE))
                .border_color(gpui_kit::transparent_black())
                .cursor_pointer()
                .hover(|s| s.text_color(c(theme::TEXT)))
                .on_click(
                    cx.listener(move |this, _, window, cx| on_switch(this, which, window, cx)),
                )
        }
    };
    div()
        .flex()
        .items_end()
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(tab_of(
            DocView::Form,
            tr("ui.catalog.view.form"),
            AppIcon::Form,
            cx,
        ))
        .child(tab_of(
            DocView::Yaml,
            tr("ui.catalog.view.yaml"),
            AppIcon::FileCode,
            cx,
        ))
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

pub fn dialog_title(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(18.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into())
}

/// A button that cannot be used now (dimmed, no pointer).
pub fn disabled(b: Stateful<Div>) -> Stateful<Div> {
    b.opacity(0.45).cursor_default()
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
    on_ack: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    cx: &mut Context<Shell>,
) -> Div {
    let mut body = div()
        .flex()
        .flex_col()
        .gap_3()
        .child(dialog_title(trf(title_key, &[("name", d.name.clone())])))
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
    pub view: DocView,
    pub used_by: Vec<UsedBy>,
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
        let yaml = cx.new(|cx| {
            let mut state = EditorState::new(window, cx)
                .language("yaml")
                .line_number(true);
            state.set_value(text, window, cx);
            state
        });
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
            view: DocView::Form,
            used_by: source.used_by,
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
        self.view = DocView::Yaml;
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

/// "Used by": one chip per file.
pub fn used_by_row(used_by: &[UsedBy]) -> Div {
    let mut row = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_1p5()
        .text_size(px(theme::TEXT_META))
        .child(
            div()
                .text_color(c(theme::TEXT_SUBTLE))
                .child(tr("ui.catalog.used_by.label")),
        );
    if used_by.is_empty() {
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
        .items_center()
        .gap_1()
        .text_size(px(theme::TEXT_META))
        .text_color(c(theme::DANGER))
        .child(icon(AppIcon::CircleAlert, 12.))
        .child(text.into())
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
        .w(px(290.))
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
    let mut row = div()
        .id(id)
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
    use super::{AppIcon, CatalogIcons};
    use gpui_kit::AssetSource;

    #[test]
    fn every_icon_is_embedded() {
        for icon in AppIcon::ALL {
            let path = icon.name().path();
            assert!(
                CatalogIcons.load(&path).unwrap().is_some(),
                "{icon:?} ({path}) is not embedded"
            );
        }
    }

    #[test]
    fn short_paths_keep_the_folder_and_the_file() {
        let p = std::path::Path::new("/home/me/HoneyPot/agents/dev.yaml");
        assert_eq!(super::short_path(p), "agents/dev.yaml");
    }
}
