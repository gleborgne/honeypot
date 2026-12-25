//! Projects: the list of the projects, the creation of one, and the page of one project, where
//! everything of `project.yaml` and `AGENTS.md` is seen and edited. The settings of the machine
//! (language, notifications, harnesses) are in `global_settings.rs`.
//!
//! - All projects (header filter on "All projects"): the list, or how to create the first one.
//! - One project: its configuration (form or YAML, one draft, one Save) with its repositories
//!   and their git state, its instructions, the agents of its own folder and the permissions it
//!   learned. A back arrow goes to the list. Leaving with unsaved changes asks first; a file changed elsewhere meanwhile is
//!   said, with the choice to reload it or to keep this version.

use std::time::{Duration, Instant};

use gpui_kit::component::input::{EditorState, TextareaState};
use gpui_kit::*;
use honeypot_core::{GroupId, ProjectId};

use crate::app::{Route, Shell};
use crate::screens::project_form::{FormTarget, ProjectForm};
use crate::screens::project_learned;
use honeypot_client::config::{ConfigDiagnostic, ProjectConfigFile, RepoStatus};
use honeypot_client::*;
use honeypot_ui::theme::{self, c};
use honeypot_ui::view_switch::ViewMode;

mod cards;
mod create;
mod demos;
mod detail;
mod dialog;
mod drafts;
mod guard;
mod list;
mod loading;
mod on_machines;
mod saving;

use create::render_create;
pub use create::{open_create, open_create_with, to_list};
pub use demos::{DEMOS, demo};
use detail::render_detail;
pub use dialog::{open_dialog, render_dialog};
pub use guard::{guard_overlay, hold};
use list::render_list;
pub use loading::{come_back, enter, refresh};

/// How long "Saved" stays next to the button.
const SAVED_FOR: Duration = Duration::from_secs(4);
/// How often the page reads the files and the git state again.
const REFRESH_EVERY: Duration = Duration::from_secs(4);

/// Where the user wanted to go when the guard of unsaved changes stopped them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pending {
    Route(Route),
    Project(Option<ProjectId>),
    /// Leave the creation form.
    CloseCreate,
    /// Close the window over the Projects view.
    CloseDialog,
    /// From that window to the page of the project.
    Page(ProjectId),
}

/// The file changed elsewhere since it was read.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Conflict {
    /// The hash of the file on disk now (`None`: unknown, reload to see it).
    current: Option<String>,
}

/// The page of one project.
pub struct Detail {
    id: ProjectId,
    /// The files as read (`None` while loading).
    file: Option<ProjectConfigFile>,
    mode: ViewMode,
    form: ProjectForm,
    yaml: Entity<EditorState>,
    /// The YAML text does not parse: why, and the view stays on YAML.
    yaml_error: Option<String>,
    /// The YAML view was generated from the form (the comments of the file are not in it).
    yaml_generated: bool,
    diagnostics: Vec<ConfigDiagnostic>,
    warnings: Vec<ConfigDiagnostic>,
    conflict: Option<Conflict>,
    saving: bool,
    saved_at: Option<Instant>,
    error: Option<String>,
    prompt: Entity<TextareaState>,
    prompt_saving: bool,
    prompt_saved_at: Option<Instant>,
    prompt_conflict: Option<Conflict>,
    prompt_error: Option<String>,
    repos: Vec<RepoStatus>,
    agents: Vec<AgentDetail>,
}

/// The creation form.
pub struct Create {
    /// The group it goes in once created.
    group: Option<GroupId>,
    form: ProjectForm,
    prompt: Entity<TextareaState>,
    diagnostics: Vec<ConfigDiagnostic>,
    id_error: Option<SharedString>,
    error: Option<String>,
    saving: bool,
}

#[derive(Default)]
pub struct SettingsState {
    detail: Option<Detail>,
    create: Option<Create>,
    /// `detail` is shown in a window over the Projects view (`dialog.rs`).
    pub dialog: bool,
    pub learned: project_learned::LearnedState,
    guard: Option<Pending>,
    in_flight: bool,
    last_read: Option<Instant>,
    /// A `--screen` demo to put on screen once the project is read.
    demo: Option<String>,
    /// The page scroll, so a demo can show the bottom of the page.
    scroll: ScrollHandle,
}

/// The project being created will go in this group.
pub fn create_in(shell: &mut Shell, group: GroupId) {
    if let Some(create) = shell.settings.create.as_mut() {
        create.group = Some(group);
    }
}

/// The form of `target`, to change it from a callback.
pub fn form_mut(shell: &mut Shell, target: FormTarget) -> Option<&mut ProjectForm> {
    match target {
        FormTarget::Create => shell.settings.create.as_mut().map(|c| &mut c.form),
        FormTarget::Edit => shell.settings.detail.as_mut().map(|d| &mut d.form),
    }
}

// ---------------------------------------------------------------- render

/// Reading width of the settings pages.
pub const PAGE_WIDTH: f32 = 960.;

fn page() -> Div {
    div()
        .flex()
        .flex_col()
        .gap_4()
        .w_full()
        .max_w(px(PAGE_WIDTH))
        .p_6()
}

fn scroll(id: &'static str, handle: &ScrollHandle, page: Div) -> Stateful<Div> {
    div()
        .id(id)
        .track_scroll(handle)
        .size_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .child(page.flex_none())
}

fn mono_meta(text: impl Into<SharedString>) -> Div {
    div()
        .font_family(theme::mono())
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .overflow_hidden()
        .text_ellipsis()
        .whitespace_nowrap()
        .child(text.into())
}

pub fn render(shell: &mut Shell, _window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let page = if shell.settings.create.is_some() {
        render_create(shell, cx)
    } else if shell.project.is_some() {
        render_detail(shell, cx)
    } else {
        render_list(shell, cx)
    };
    let width = if list::wide(shell) {
        list::WIDE
    } else {
        PAGE_WIDTH
    };
    // The Configuration sub-navigation (`screens/config.rs`) goes to "This machine".
    let page = div()
        .w_full()
        .max_w(px(width))
        .flex()
        .flex_col()
        .child(page.pt_6());
    div()
        .relative()
        .size_full()
        .child(scroll("settings", &shell.settings.scroll, page))
        .into_any_element()
}

/// Esc: closes the "unsaved changes" question and stays on the page. `true` when it closed.
pub fn close_guard(shell: &mut Shell) -> bool {
    shell.settings.guard.take().is_some()
}

/// Esc: closes the window of a project, else cancels the revocation of a learned permission. `true` when something closed.
pub fn close_dialog(shell: &mut Shell, cx: &App) -> bool {
    if shell.settings.dialog {
        dialog::close(shell, cx);
        return true;
    }
    shell.route == Route::Settings
        && !shell.settings.learned.revoking
        && shell.settings.learned.confirm.take().is_some()
}
