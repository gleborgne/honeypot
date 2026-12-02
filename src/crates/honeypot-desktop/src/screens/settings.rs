//! Projects: the list of the projects, the creation of one, and the page of one project, where
//! everything of `projet.yaml` and `AGENTS.md` is seen and edited. The settings of the machine
//! (language, notifications, harnesses) are in `global_settings.rs`.
//!
//! - All projects (header filter on "All projects"): the list, or how to create the first one.
//! - One project: its repositories with their git state, what runs, its agents, its
//!   configuration (form or YAML, one draft, one Save), its instructions and the permissions it
//!   learned. Leaving with unsaved changes asks first; a file changed elsewhere meanwhile is
//!   said, with the choice to reload it or to keep this version.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui_kit::component::input::{Editor, EditorState, Textarea, TextareaState};
use gpui_kit::*;
use honeypot_core::{ExecutionStatus, ProjectId};

use crate::app::{Route, Shell};
use crate::client::config::{
    ConfigDiagnostic, ProjectConfigDraft, ProjectConfigFile, RepoStatus, Saved, WriteOutcome,
};
use crate::client::*;
use crate::components::*;
use crate::i18n::{tr, trf, trn};
use crate::screens::project_form::{self, FormTarget, ProjectForm, field_error, labelled};
use crate::screens::{project_learned, remove_project};
use crate::theme::{self, c};
use crate::view_switch::{self, ViewMode};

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
    /// Names of the projects (the list shows names, not ids).
    names: HashMap<ProjectId, String>,
    pub learned: project_learned::LearnedState,
    guard: Option<Pending>,
    in_flight: bool,
    last_read: Option<Instant>,
    /// A `--screen` demo to put on screen once the project is read.
    demo: Option<String>,
}

fn prompt_area(window: &mut Window, cx: &mut Context<Shell>) -> Entity<TextareaState> {
    let area = cx.new(|cx| {
        TextareaState::new(window, cx)
            .auto_grow(6, 24)
            .placeholder(tr("ui.project.prompt_placeholder"))
    });
    cx.subscribe_in(
        &area,
        window,
        |_: &mut Shell, _, event: &gpui_kit::component::input::InputEvent, _, cx| {
            if matches!(event, gpui_kit::component::input::InputEvent::Change) {
                cx.notify();
            }
        },
    )
    .detach();
    area
}

fn yaml_area(window: &mut Window, cx: &mut Context<Shell>) -> Entity<EditorState> {
    let editor = view_switch::yaml_editor(window, cx);
    cx.subscribe_in(
        &editor,
        window,
        |_: &mut Shell, _, event: &gpui_kit::component::input::InputEvent, _, cx| {
            if matches!(event, gpui_kit::component::input::InputEvent::Change) {
                cx.notify();
            }
        },
    )
    .detach();
    editor
}

impl Detail {
    fn new(id: ProjectId, window: &mut Window, cx: &mut Context<Shell>) -> Self {
        Self {
            id,
            file: None,
            mode: ViewMode::Form,
            form: ProjectForm::new(window, cx),
            yaml: yaml_area(window, cx),
            yaml_error: None,
            yaml_generated: false,
            diagnostics: Vec::new(),
            warnings: Vec::new(),
            conflict: None,
            saving: false,
            saved_at: None,
            error: None,
            prompt: prompt_area(window, cx),
            prompt_saving: false,
            prompt_saved_at: None,
            prompt_conflict: None,
            prompt_error: None,
            repos: Vec::new(),
            agents: Vec::new(),
        }
    }

    /// The configuration differs from the file.
    fn config_dirty(&self, cx: &App) -> bool {
        let Some(file) = &self.file else {
            return false;
        };
        match self.mode {
            ViewMode::Form => self.form.draft(cx).as_ref() != Some(&file.config),
            ViewMode::Yaml => self.yaml.read(cx).value().as_ref() != file.text,
        }
    }

    fn prompt_dirty(&self, cx: &App) -> bool {
        self.file
            .as_ref()
            .is_some_and(|f| self.prompt.read(cx).value().as_ref() != f.prompt.text)
    }

    /// Puts the file in the fields (after a read, a save or a reload).
    fn take_config(
        &mut self,
        file: &ProjectConfigFile,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        self.form.fill(&file.config, window, cx);
        let text = file.text.clone();
        self.yaml.update(cx, |s, cx| s.set_value(text, window, cx));
        self.yaml_generated = false;
        self.yaml_error = None;
        self.diagnostics.clear();
        view_switch::show_diagnostics(&self.yaml, &[], cx);
        self.conflict = None;
    }

    fn take_prompt(
        &mut self,
        file: &ProjectConfigFile,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        let text = file.prompt.text.clone();
        self.prompt
            .update(cx, |s, cx| s.set_value(text, window, cx));
        self.prompt_conflict = None;
    }
}

impl Create {
    fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        Self {
            form: ProjectForm::blank(window, cx),
            prompt: prompt_area(window, cx),
            diagnostics: Vec::new(),
            id_error: None,
            error: None,
            saving: false,
        }
    }

    fn touched(&self, cx: &App) -> bool {
        self.form.touched(cx) || !self.prompt.read(cx).value().trim().is_empty()
    }
}

/// The form of `target`, to change it from a callback.
pub fn form_mut(shell: &mut Shell, target: FormTarget) -> Option<&mut ProjectForm> {
    match target {
        FormTarget::Create => shell.settings.create.as_mut().map(|c| &mut c.form),
        FormTarget::Edit => shell.settings.detail.as_mut().map(|d| &mut d.form),
    }
}

// ---------------------------------------------------------------- loading

/// Loads what the page needs (route entered, project changed).
pub fn enter(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    match shell.project.clone() {
        None => {
            shell.settings.detail = None;
            shell.settings.learned = Default::default();
            read_names(shell, window, cx);
        }
        Some(project) => {
            if shell.settings.detail.as_ref().map(|d| &d.id) != Some(&project) {
                shell.settings.detail = Some(Detail::new(project.clone(), window, cx));
                shell.settings.learned = Default::default();
            }
            read_project(shell, true, window, cx);
        }
    }
}

/// Reads again, now and then, what may have changed outside (called with every live reload).
pub fn refresh(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let st = &shell.settings;
    if st.in_flight || st.last_read.is_some_and(|t| t.elapsed() < REFRESH_EVERY) {
        return;
    }
    let loaded = st.detail.as_ref().is_some_and(|d| d.file.is_some());
    match shell.project {
        None => read_names(shell, window, cx),
        Some(_) if loaded => read_project(shell, false, window, cx),
        Some(_) => {}
    }
}

fn read_names(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let ids: Vec<ProjectId> = shell.store.projects.iter().map(|p| p.id.clone()).collect();
    shell.settings.in_flight = true;
    shell.settings.last_read = Some(Instant::now());
    shell.call(
        window,
        cx,
        move |client| {
            Ok(ids
                .into_iter()
                .map(|id| {
                    // Unreadable: the id stands for the name (an empty name is never shown).
                    let name = client
                        .project_config(&id)
                        .map(|f| f.config.name)
                        .unwrap_or_default();
                    (id, name)
                })
                .collect::<HashMap<_, _>>())
        },
        |shell, names, _, cx| {
            shell.settings.in_flight = false;
            shell.settings.names = names;
            cx.notify();
        },
    );
}

/// The name of a project (its id until the names are read).
pub fn project_name(shell: &Shell, project: &ProjectId) -> String {
    shell
        .settings
        .names
        .get(project)
        .filter(|n| !n.is_empty())
        .cloned()
        .unwrap_or_else(|| project.to_string())
}

/// Reads the names of the projects once (the header and the switcher show them).
pub fn ensure_names(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let missing = shell
        .store
        .projects
        .iter()
        .any(|p| !shell.settings.names.contains_key(&p.id));
    let idle = !shell.settings.in_flight
        && shell
            .settings
            .last_read
            .is_none_or(|t| t.elapsed() > Duration::from_secs(1));
    if missing && idle {
        read_names(shell, window, cx);
    }
}

type ProjectRead = (
    ClientResult<ProjectConfigFile>,
    Vec<RepoStatus>,
    Option<config::LearnedPermissions>,
    Vec<AgentDetail>,
);

/// Reads the project. `fresh`: the fields take the file whatever they hold.
fn read_project(shell: &mut Shell, fresh: bool, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(project) = shell.project.clone() else {
        return;
    };
    shell.settings.in_flight = true;
    shell.settings.last_read = Some(Instant::now());
    shell.call(
        window,
        cx,
        move |client| -> ClientResult<ProjectRead> {
            Ok((
                client.project_config(&project),
                client.repos_status(&project).unwrap_or_default(),
                client.learned_permissions(&project).ok(),
                client.agents(Some(&project)).unwrap_or_default(),
            ))
        },
        move |shell, (file, repos, learned, agents), window, cx| {
            shell.settings.in_flight = false;
            apply_read(shell, fresh, file, repos, learned, agents, window, cx);
        },
    );
}

#[allow(clippy::too_many_arguments)]
fn apply_read(
    shell: &mut Shell,
    fresh: bool,
    file: ClientResult<ProjectConfigFile>,
    repos: Vec<RepoStatus>,
    learned: Option<config::LearnedPermissions>,
    agents: Vec<AgentDetail>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(d) = shell.settings.detail.as_mut() else {
        return;
    };
    if Some(&d.id) != shell.project.as_ref() {
        return;
    }
    d.repos = repos;
    d.agents = agents;
    if learned.is_some() {
        shell.settings.learned.data = learned;
    }
    let file = match file {
        Ok(file) => file,
        Err(e) => {
            d.error = Some(e.to_string());
            return;
        }
    };
    d.error = None;
    shell
        .settings
        .names
        .insert(d.id.clone(), file.config.name.clone());
    match d.file.clone() {
        Some(old) if !fresh => {
            // Changed outside the app: taken when nothing is being edited, said otherwise.
            if old.hash != file.hash {
                if d.config_dirty(cx) {
                    d.conflict = Some(Conflict {
                        current: Some(file.hash.clone()),
                    });
                } else {
                    d.take_config(&file, window, cx);
                }
            }
            if old.prompt.hash != file.prompt.hash {
                if d.prompt_dirty(cx) {
                    d.prompt_conflict = Some(Conflict {
                        current: file.prompt.hash.clone(),
                    });
                } else {
                    d.take_prompt(&file, window, cx);
                }
            }
            // Keep the base the edits were made from while a conflict is open.
            let mut kept = file;
            if d.conflict.is_some() {
                let old = old.clone();
                kept.hash = old.hash;
                kept.text = old.text;
                kept.config = old.config;
            }
            if d.prompt_conflict.is_some() {
                kept.prompt = old.prompt.clone();
            }
            d.file = Some(kept);
        }
        _ => {
            d.take_config(&file, window, cx);
            d.take_prompt(&file, window, cx);
            d.file = Some(file);
        }
    }
    if let Some(demo) = shell.settings.demo.take() {
        apply_demo(shell, &demo, window, cx);
    }
    cx.notify();
}

// ---------------------------------------------------------------- the guard

/// Whether something typed would be lost by leaving.
pub fn has_unsaved(shell: &Shell, cx: &App) -> bool {
    if let Some(create) = &shell.settings.create {
        return create.touched(cx);
    }
    shell
        .settings
        .detail
        .as_ref()
        .is_some_and(|d| d.config_dirty(cx) || d.prompt_dirty(cx))
}

/// Stops a navigation that would lose unsaved changes, and asks. `true`: stopped.
pub fn hold(shell: &mut Shell, pending: Pending, cx: &mut Context<Shell>) -> bool {
    if shell.route != Route::Settings || shell.settings.guard.is_some() || !has_unsaved(shell, cx) {
        return false;
    }
    shell.settings.guard = Some(pending);
    cx.notify();
    true
}

fn leave(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(pending) = shell.settings.guard.take() else {
        return;
    };
    shell.settings.create = None;
    shell.settings.detail = None;
    match pending {
        Pending::Route(route) => shell.go(route, window, cx),
        Pending::Project(project) => shell.set_project(project, window, cx),
        Pending::CloseCreate => enter(shell, window, cx),
    }
    cx.notify();
}

fn guard_dialog(cx: &mut Context<Shell>) -> AnyElement {
    let panel = card()
        .w(px(480.))
        .p_5()
        .gap_3()
        .rounded(theme::radius_section())
        .shadow_lg()
        .child(
            div()
                .text_size(px(18.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr("ui.project.guard_title")),
        )
        .child(div().child(tr("ui.project.guard_body")))
        .child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .pt_2()
                .child(
                    button("guard-leave", tr("ui.project.guard_leave"), BtnKind::Danger)
                        .on_click(cx.listener(|this, _, window, cx| leave(this, window, cx))),
                )
                .child(
                    button("guard-stay", tr("ui.project.guard_stay"), BtnKind::Primary).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.settings.guard = None;
                            cx.notify();
                        }),
                    ),
                ),
        );
    div()
        .id("guard-scrim")
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(theme::scrim())
        .occlude()
        .child(panel)
        .into_any_element()
}

// ---------------------------------------------------------------- actions

/// Opens the creation form (switcher menu, empty state, onboarding).
pub fn open_create(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if shell.route != Route::Settings {
        shell.go(Route::Settings, window, cx);
    }
    if shell.route != Route::Settings {
        return; // the guard of another screen stopped the navigation
    }
    if shell
        .settings
        .detail
        .as_ref()
        .is_some_and(|d| d.config_dirty(cx) || d.prompt_dirty(cx))
    {
        shell.settings.guard = Some(Pending::Route(Route::Settings));
        cx.notify();
        return;
    }
    shell.settings.create = Some(Create::new(window, cx));
    cx.notify();
}

fn close_create(shell: &mut Shell, cx: &mut Context<Shell>) {
    if hold(shell, Pending::CloseCreate, cx) {
        return;
    }
    shell.settings.create = None;
    cx.notify();
}

fn create(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(st) = shell.settings.create.as_mut() else {
        return;
    };
    let Some(draft) = st.form.draft(cx) else {
        return; // the concurrency field says why
    };
    let id = st.form.id_value(cx);
    let prompt = st.prompt.read(cx).value().to_string();
    st.saving = true;
    st.error = None;
    st.id_error = None;
    cx.notify();
    shell.call(
        window,
        cx,
        move |client| {
            let created = client.create_project(id.as_deref(), &draft);
            // The instructions are a file of their own, written once the project exists.
            if let Ok(WriteOutcome::Saved(project)) = &created
                && !prompt.trim().is_empty()
            {
                let _ = client.save_project_prompt(project, None, &prompt);
            }
            Ok(created)
        },
        |shell, created, window, cx| {
            let Some(st) = shell.settings.create.as_mut() else {
                return;
            };
            st.saving = false;
            match created {
                Ok(WriteOutcome::Saved(project)) => {
                    shell.settings.create = None;
                    shell.set_project(Some(project), window, cx);
                }
                Ok(WriteOutcome::Invalid(diagnostics)) => st.diagnostics = diagnostics,
                Ok(WriteOutcome::Conflict { .. }) => {
                    st.id_error = Some(tr("ui.project.id_exists"));
                }
                Err(ClientError::Api { code, .. }) if code == "config_exists" => {
                    st.id_error = Some(tr("ui.project.id_exists"));
                }
                Err(e) => st.error = Some(e.to_string()),
            }
            cx.notify();
        },
    );
}

/// Saves the configuration, from the view on screen. `over`: the hash to write over (the user
/// chose to keep their version after a conflict).
fn save(shell: &mut Shell, over: Option<String>, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(d) = shell.settings.detail.as_mut() else {
        return;
    };
    let Some(file) = &d.file else {
        return;
    };
    let hash = over.unwrap_or_else(|| file.hash.clone());
    let project = d.id.clone();
    enum Body {
        Draft(ProjectConfigDraft),
        Text(String),
    }
    let body = match d.mode {
        ViewMode::Form => match d.form.draft(cx) {
            Some(draft) => Body::Draft(draft),
            None => return,
        },
        ViewMode::Yaml => Body::Text(d.yaml.read(cx).value().to_string()),
    };
    d.saving = true;
    d.error = None;
    cx.notify();
    shell.call(
        window,
        cx,
        move |client| {
            let outcome = match &body {
                Body::Draft(draft) => client.save_project_config(&project, &hash, draft),
                Body::Text(text) => client.save_project_text(&project, &hash, text),
            };
            Ok((outcome, client.project_config(&project)))
        },
        |shell, (outcome, file), window, cx| {
            let Some(d) = shell.settings.detail.as_mut() else {
                return;
            };
            d.saving = false;
            on_saved(d, outcome, file, window, cx);
            cx.notify();
        },
    );
}

fn on_saved(
    d: &mut Detail,
    outcome: ClientResult<WriteOutcome<Saved>>,
    file: ClientResult<ProjectConfigFile>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    match outcome {
        Ok(WriteOutcome::Saved(saved)) => {
            d.saved_at = Some(Instant::now());
            d.warnings = saved.warnings;
            if let Ok(file) = file {
                let mode = d.mode;
                d.take_config(&file, window, cx);
                // The prompt keeps what is being typed in it.
                let mut kept = file;
                if let Some(old) = &d.file {
                    kept.prompt = old.prompt.clone();
                }
                d.file = Some(kept);
                d.mode = mode;
            }
        }
        Ok(WriteOutcome::Conflict { current_hash }) => {
            d.conflict = Some(Conflict {
                current: current_hash,
            })
        }
        Ok(WriteOutcome::Invalid(diagnostics)) => {
            if d.mode == ViewMode::Yaml {
                view_switch::show_diagnostics(&d.yaml, &diagnostics, cx);
            }
            d.diagnostics = diagnostics;
        }
        Err(e) => d.error = Some(e.to_string()),
    }
}

/// Puts the file on disk in the fields, dropping the edits.
fn reload(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if let Some(d) = shell.settings.detail.as_mut() {
        d.conflict = None;
        d.prompt_conflict = None;
    }
    read_project(shell, true, window, cx);
}

fn cancel_edits(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(d) = shell.settings.detail.as_mut() else {
        return;
    };
    if let Some(file) = d.file.clone() {
        d.take_config(&file, window, cx);
        d.warnings.clear();
    }
    cx.notify();
}

fn switch_view(shell: &mut Shell, mode: ViewMode, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(d) = shell.settings.detail.as_mut() else {
        return;
    };
    let Some(file) = d.file.clone() else {
        return;
    };
    match mode {
        ViewMode::Yaml => {
            let Some(draft) = d.form.draft(cx) else {
                return; // a field says what to fix first
            };
            let (text, generated) = if draft == file.config {
                (file.text.clone(), false)
            } else {
                (serde_yaml_ng::to_string(&draft).unwrap_or_default(), true)
            };
            d.yaml.update(cx, |s, cx| s.set_value(text, window, cx));
            d.yaml_generated = generated;
            d.mode = ViewMode::Yaml;
            view_switch::show_diagnostics(&d.yaml, &d.diagnostics, cx);
        }
        ViewMode::Form => {
            let text = d.yaml.read(cx).value().to_string();
            match serde_yaml_ng::from_str::<ProjectConfigDraft>(&text) {
                Ok(draft) => {
                    d.form.fill(&draft, window, cx);
                    d.yaml_error = None;
                    d.mode = ViewMode::Form;
                }
                Err(e) => {
                    let line = e.location().map(|l| l.line()).unwrap_or_default();
                    d.yaml_error = Some(if line > 0 {
                        trf(
                            "ui.project.yaml_parse_line",
                            &[("line", line.to_string()), ("reason", e.to_string())],
                        )
                        .to_string()
                    } else {
                        trf("ui.project.yaml_parse", &[("reason", e.to_string())]).to_string()
                    });
                }
            }
        }
    }
    cx.notify();
}

fn save_prompt(
    shell: &mut Shell,
    over: Option<Option<String>>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(d) = shell.settings.detail.as_mut() else {
        return;
    };
    let Some(file) = &d.file else {
        return;
    };
    let hash = over.unwrap_or_else(|| file.prompt.hash.clone());
    let text = d.prompt.read(cx).value().to_string();
    let project = d.id.clone();
    d.prompt_saving = true;
    d.prompt_error = None;
    cx.notify();
    shell.call(
        window,
        cx,
        move |client| {
            let outcome = client.save_project_prompt(&project, hash.as_deref(), &text);
            Ok((outcome, client.project_config(&project)))
        },
        |shell, (outcome, file), _, cx| {
            let Some(d) = shell.settings.detail.as_mut() else {
                return;
            };
            d.prompt_saving = false;
            match outcome {
                Ok(WriteOutcome::Saved(_)) => {
                    d.prompt_saved_at = Some(Instant::now());
                    d.prompt_conflict = None;
                    if let (Ok(new), Some(old)) = (file, d.file.as_mut()) {
                        old.prompt = new.prompt;
                    }
                }
                Ok(WriteOutcome::Conflict { current_hash }) => {
                    d.prompt_conflict = Some(Conflict {
                        current: current_hash,
                    })
                }
                Ok(WriteOutcome::Invalid(diags)) => {
                    d.prompt_error = diags.first().map(|d| d.text())
                }
                Err(e) => d.prompt_error = Some(e.to_string()),
            }
            cx.notify();
        },
    );
}

fn cancel_prompt(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if let Some(d) = shell.settings.detail.as_mut()
        && let Some(file) = d.file.clone()
    {
        d.take_prompt(&file, window, cx);
    }
    cx.notify();
}

fn open_remove(shell: &mut Shell, cx: &mut Context<Shell>) {
    let Some(d) = &shell.settings.detail else {
        return;
    };
    let folder = d
        .file
        .as_ref()
        .and_then(|f| f.path.parent().map(|p| p.to_path_buf()));
    let repos = d
        .file
        .as_ref()
        .map(|f| f.config.repos.iter().map(|r| r.path.clone()).collect())
        .unwrap_or_default();
    let name = d
        .file
        .as_ref()
        .map(|f| f.config.name.clone())
        .unwrap_or_default();
    shell.remove_project = Some(
        remove_project::RemoveProjectDialog::new(d.id.clone(), &shell.store.tasks)
            .with_details(name, folder, repos),
    );
    cx.notify();
}

// ---------------------------------------------------------------- `--screen` demos

/// Names of `--screen` that show a state of this page (see `main.rs`).
pub const DEMOS: &[&str] = &[
    "projects",
    "project-empty",
    "project",
    "project-yaml",
    "project-yaml-error",
    "project-invalid",
    "project-conflict",
    "project-guard",
    "project-revoke",
    "project-delete",
    "project-delete-blocked",
    "project-new",
    "project-new-error",
];

/// Starts a demo: the project to show, and the state to put on it once read.
pub fn demo(shell: &mut Shell, name: &str, window: &mut Window, cx: &mut Context<Shell>) {
    match name {
        "projects" | "project-empty" => {}
        "project-new" | "project-new-error" => {
            open_create(shell, window, cx);
            if name == "project-new-error" {
                fill_create_error(shell, window, cx);
            }
        }
        _ => {
            shell.settings.demo = Some(name.to_owned());
            shell.set_project(Some(ProjectId::from("honeypot")), window, cx);
        }
    }
}

fn diag(
    key: &str,
    message: SharedString,
    args: &[(&str, &str)],
    line: Option<u32>,
) -> ConfigDiagnostic {
    ConfigDiagnostic {
        severity: config::DiagnosticSeverity::Error,
        key: key.into(),
        args: args
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        message: message.to_string(),
        path: "projet.yaml".into(),
        line,
        column: None,
    }
}

fn fill_create_error(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(st) = shell.settings.create.as_mut() else {
        return;
    };
    project_form::set_text(&st.form.id, "honeypot", window, cx);
    project_form::set_text(&st.form.max_agents, "0", window, cx);
    st.form.add_repo(
        config::RepoDraft {
            name: "client-portail-evenementiel-application-mobile-et-web".into(),
            path: String::new(),
            ..Default::default()
        },
        window,
        cx,
    );
    st.id_error = Some(tr("ui.project.id_exists"));
    st.diagnostics = vec![
        diag(
            "config.diag.empty_field",
            "\"name\" must not be empty".into(),
            &[("field", "name")],
            None,
        ),
        diag(
            "config.diag.max_agents_zero",
            "max_agents must be at least 1".into(),
            &[],
            None,
        ),
        diag(
            "config.diag.empty_field",
            "\"repos.client-portail-evenementiel-application-mobile-et-web.path\" must not be empty"
                .into(),
            &[(
                "field",
                "repos.client-portail-evenementiel-application-mobile-et-web.path",
            )],
            None,
        ),
    ];
}

fn apply_demo(shell: &mut Shell, name: &str, window: &mut Window, cx: &mut Context<Shell>) {
    match name {
        "project-yaml" => switch_view(shell, ViewMode::Yaml, window, cx),
        "project-yaml-error" => {
            switch_view(shell, ViewMode::Yaml, window, cx);
            if let Some(d) = shell.settings.detail.as_mut() {
                let text = "name: HoneyPot\nrepos:\n  - name: honeypot-core\n    path: [~/code/honeypot-core\nmax_agents: 4\n";
                d.yaml.update(cx, |s, cx| s.set_value(text, window, cx));
            }
            switch_view(shell, ViewMode::Form, window, cx);
            if let Some(d) = shell.settings.detail.as_mut() {
                let diags = vec![diag(
                    "config.diag.read_error",
                    tr("ui.project.demo_yaml_error"),
                    &[],
                    Some(4),
                )];
                view_switch::show_diagnostics(&d.yaml, &diags, cx);
                d.diagnostics = diags;
            }
        }
        "project-invalid" => {
            if let Some(d) = shell.settings.detail.as_mut() {
                project_form::set_text(&d.form.max_agents, "0", window, cx);
                d.diagnostics = vec![
                    diag(
                        "config.diag.max_agents_zero",
                        "max_agents must be at least 1".into(),
                        &[],
                        None,
                    ),
                    diag(
                        "config.diag.duplicate_repo",
                        "two repositories are named \"honeypot-core\"".into(),
                        &[("name", "honeypot-core")],
                        None,
                    ),
                ];
            }
        }
        "project-conflict" | "project-guard" => {
            if let Some(d) = shell.settings.detail.as_mut() {
                project_form::set_text(&d.form.name, "HoneyPot (desktop)", window, cx);
                if name == "project-conflict" {
                    d.conflict = Some(Conflict {
                        current: Some("changed".into()),
                    });
                }
            }
            if name == "project-guard" {
                shell.settings.guard = Some(Pending::Route(Route::Cockpit));
            }
        }
        "project-revoke" => {
            shell.settings.learned.confirm = shell
                .settings
                .learned
                .data
                .as_ref()
                .and_then(|l| l.agents.first())
                .map(|a| config::RevokeRule {
                    category: "run_commands".into(),
                    pattern: Some("npm run lint".into()),
                    agent: Some(a.name.clone()),
                });
        }
        "project-delete" | "project-delete-blocked" => {
            open_remove(shell, cx);
            if let Some(dialog) = shell.remove_project.as_mut() {
                dialog.delete_files = true;
                if name == "project-delete-blocked" {
                    dialog.kept_files = true;
                }
            }
        }
        _ => {}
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

/// The two halves of the settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    /// The projects and their own settings.
    Projects,
    /// The settings of this machine (root folder, language, notifications, harnesses).
    Machine,
}

/// "Projects | This machine" at the top of both settings pages.
pub fn settings_tabs(current: SettingsTab, cx: &mut Context<Shell>) -> Div {
    view_switch::segmented(
        "settings-tabs",
        current,
        &[
            (
                SettingsTab::Projects,
                AppIcon::FolderOpen,
                tr("ui.settings.tab.projects"),
            ),
            (
                SettingsTab::Machine,
                AppIcon::Settings,
                tr("ui.settings.tab.machine"),
            ),
        ],
        cx,
        |this: &mut Shell, tab, window, cx| match tab {
            SettingsTab::Projects => this.go(Route::Settings, window, cx),
            SettingsTab::Machine => this.go(Route::GlobalSettings, window, cx),
        },
    )
}

fn scroll(id: &'static str, page: Div) -> Stateful<Div> {
    div()
        .id(id)
        .size_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .child(page.flex_none())
}

fn mono_meta(text: impl Into<SharedString>) -> Div {
    div()
        .font_family(theme::MONO)
        .text_size(px(theme::TEXT_META))
        .text_color(c(theme::TEXT_SUBTLE))
        .overflow_hidden()
        .text_ellipsis()
        .whitespace_nowrap()
        .child(text.into())
}

fn machine_card(cx: &mut Context<Shell>) -> Div {
    card()
        .p_4()
        .flex_row()
        .items_center()
        .gap_3()
        .child(icon(AppIcon::Settings, ICON).text_color(c(theme::TEXT_SUBTLE)))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .child(tr("ui.settings.machine")),
                )
                .child(muted(tr("ui.settings.machine_help"))),
        )
        .child(
            button(
                "settings-machine",
                tr("ui.settings.machine_open"),
                BtnKind::Secondary,
            )
            .on_click(
                cx.listener(|this, _, window, cx| this.go(Route::GlobalSettings, window, cx)),
            ),
        )
}

/// No project yet: what a project is, and the button to create one.
fn no_project(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let projects_dir = shell
        .global
        .view
        .as_ref()
        .map(|v| v.active_root.join("projets"));
    let mut actions = div().flex().gap_2().child(
        button_with_icon(
            "settings-create-first",
            AppIcon::Plus,
            tr("ui.project.create_first"),
            BtnKind::Primary,
        )
        .on_click(cx.listener(|this, _, window, cx| open_create(this, window, cx))),
    );
    if let Some(dir) = projects_dir.clone() {
        actions = actions.child(
            button_with_icon(
                "settings-open-projects",
                AppIcon::FolderOpen,
                tr("ui.settings.no_project.open"),
                BtnKind::Secondary,
            )
            .on_click(cx.listener(move |_, _, _, cx| cx.open_with_system(&dir))),
        );
    }
    actions = actions.child(
        icon_button(
            "settings-reload-projects",
            AppIcon::Refresh,
            tr("ui.settings.no_project.reload"),
            IconBtnKind::Ghost,
        )
        .on_click(cx.listener(|this, _, window, cx| {
            this.call(
                window,
                cx,
                |client| client.reload_catalog(),
                |_, (), _, _| {},
            );
        })),
    );
    let mut card = card()
        .p_6()
        .gap_3()
        .child(
            div()
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr("ui.settings.no_project.title")),
        )
        .child(div().child(tr("ui.project.empty_help")));
    if let Some(dir) = projects_dir {
        card = card.child(mono_meta(dir.display().to_string()));
    }
    card.child(actions)
}

fn render_list(shell: &mut Shell, cx: &mut Context<Shell>) -> Div {
    let mut page = page().child(
        div()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .child(page_title(tr("ui.project.list_title"))),
            )
            .child(
                button_with_icon(
                    "project-new",
                    AppIcon::Plus,
                    tr("ui.project.new"),
                    BtnKind::Primary,
                )
                .on_click(cx.listener(|this, _, window, cx| open_create(this, window, cx))),
            ),
    );
    if shell.store.projects.is_empty() {
        page = page.child(no_project(shell, cx));
    } else {
        let mut list = card().p_1();
        for (ix, project) in shell.store.projects.clone().into_iter().enumerate() {
            let id = project.id.clone();
            let name = shell
                .settings
                .names
                .get(&id)
                .cloned()
                .unwrap_or_else(|| id.to_string());
            let running = shell
                .store
                .tasks
                .iter()
                .filter(|t| t.project == id && t.status == Some(ExecutionStatus::Running))
                .count();
            let mut row = div()
                .id(SharedString::from(format!("project-row-{id}")))
                .flex()
                .items_center()
                .gap_4()
                .px_4()
                .py_3()
                .rounded(theme::radius_small())
                .cursor_pointer()
                .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(name),
                        )
                        .child(mono_meta(format!("{id} · {}", project.repos.join(", ")))),
                )
                .child(muted(trn("ui.header.active_tasks", project.active_tasks)));
            if running > 0 {
                row = row.child(tag(
                    trn("ui.project.running", running),
                    crate::viewmodel::TagKind::Run,
                ));
            }
            if ix > 0 {
                row = row.border_t_1().border_color(c(theme::BORDER));
            }
            let target = id.clone();
            list = list.child(row.on_click(cx.listener(move |this, _, window, cx| {
                this.set_project(Some(target.clone()), window, cx)
            })));
        }
        page = page.child(list);
    }
    page.child(machine_card(cx))
}

fn render_create(shell: &mut Shell, cx: &mut Context<Shell>) -> Div {
    let Some(st) = shell.settings.create.as_ref() else {
        return page();
    };
    let mut id_errors = Vec::new();
    if let Some(e) = &st.id_error {
        id_errors.push(e.clone());
    }
    let id_field = labelled(
        tr("ui.project.id"),
        Some(tr("ui.project.id_help")),
        gpui_kit::component::input::Input::new(&st.form.id),
        id_errors,
    );
    let mut form = card()
        .p_5()
        .gap_4()
        .child(project_form::render_fields(
            &st.form,
            FormTarget::Create,
            &st.diagnostics,
            &[],
            cx,
        ))
        .child(div().w(px(320.)).child(id_field))
        .child(labelled(
            tr("ui.project.prompt"),
            Some(tr("ui.project.prompt_help")),
            Textarea::new(&st.prompt),
            vec![],
        ));
    let unplaced = project_form::unplaced(&st.diagnostics);
    if !unplaced.is_empty() {
        form = form.child(view_switch::diagnostics_list(&unplaced));
    }
    if let Some(e) = &st.error {
        form = form.child(field_error(e.clone()));
    }
    let create = button_with_icon(
        "project-create",
        AppIcon::Plus,
        if st.saving {
            tr("ui.project.creating")
        } else {
            tr("ui.project.create")
        },
        BtnKind::Primary,
    );
    let create = if st.saving {
        disabled(create)
    } else {
        create.on_click(cx.listener(|this, _, window, cx| self::create(this, window, cx)))
    };
    page()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    icon_button(
                        "project-create-back",
                        AppIcon::Back,
                        tr("ui.project.back"),
                        IconBtnKind::Ghost,
                    )
                    .on_click(cx.listener(|this, _, _, cx| close_create(this, cx))),
                )
                .child(page_title(tr("ui.project.new_title"))),
        )
        .child(muted(tr("ui.project.new_help")))
        .child(form)
        .child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(
                    button(
                        "project-create-cancel",
                        tr("ui.project.cancel"),
                        BtnKind::Secondary,
                    )
                    .on_click(cx.listener(|this, _, _, cx| close_create(this, cx))),
                )
                .child(create),
        )
}

/// The bar of the configuration: what happened, and Save / Cancel.
fn save_bar(d: &Detail, cx: &mut Context<Shell>) -> Div {
    let dirty = d.config_dirty(cx);
    let mut bar = div().flex().items_center().gap_2().pt_2();
    if d.saving {
        bar = bar.child(muted(tr("ui.project.saving")));
    } else if d.saved_at.is_some_and(|t| t.elapsed() < SAVED_FOR) && !dirty {
        bar = bar.child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .text_size(px(theme::TEXT_SECONDARY))
                .text_color(c(theme::SUCCESS_TEXT))
                .child(icon(AppIcon::CircleCheck, 14.))
                .child(tr("ui.project.saved")),
        );
    } else if dirty {
        bar = bar.child(muted(tr("ui.project.unsaved")));
    }
    bar = bar.child(div().flex_1());
    let cancel = button("config-cancel", tr("ui.project.cancel"), BtnKind::Secondary);
    let save = button_with_icon(
        "config-save",
        AppIcon::Save,
        tr("ui.project.save"),
        BtnKind::Primary,
    );
    if dirty && !d.saving {
        bar.child(
            cancel.on_click(cx.listener(|this, _, window, cx| cancel_edits(this, window, cx))),
        )
        .child(save.on_click(cx.listener(|this, _, window, cx| self::save(this, None, window, cx))))
    } else {
        bar.child(disabled(cancel)).child(disabled(save))
    }
}

fn conflict_box(
    id: &'static str,
    text: SharedString,
    cx: &mut Context<Shell>,
    on_reload: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    on_keep: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded(theme::radius_small())
        .bg(theme::accent_soft())
        .border_1()
        .border_color(c(theme::ACCENT))
        .child(
            div()
                .flex()
                .items_start()
                .gap_2()
                .child(
                    div().pt(px(2.)).child(
                        icon(AppIcon::Failure, 14.).text_color(c(theme::ACCENT_TEXT_ON_SOFT)),
                    ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(theme::TEXT_SECONDARY))
                        .text_color(c(theme::ACCENT_TEXT_ON_SOFT))
                        .child(text),
                ),
        )
        .child(
            div()
                .flex()
                .gap_2()
                .child(
                    button_with_icon(
                        SharedString::from(format!("{id}-reload")),
                        AppIcon::Refresh,
                        tr("ui.project.conflict_reload"),
                        BtnKind::Secondary,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| on_reload(this, window, cx))),
                )
                .child(
                    button_with_icon(
                        SharedString::from(format!("{id}-keep")),
                        AppIcon::Save,
                        tr("ui.project.conflict_keep"),
                        BtnKind::Secondary,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| on_keep(this, window, cx))),
                ),
        )
}

fn config_card(d: &Detail, cx: &mut Context<Shell>) -> Div {
    let mut panel = card().p_5().gap_4().child(
        div()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .child(section_label(tr("ui.project.config")))
                    .child(mono_meta(
                        d.file
                            .as_ref()
                            .map(|f| f.path.display().to_string())
                            .unwrap_or_default(),
                    )),
            )
            .child(view_switch::view_switch(
                "project-view",
                d.mode,
                cx,
                switch_view,
            )),
    );
    if let Some(conflict) = &d.conflict {
        let over = conflict.current.clone();
        panel = panel.child(conflict_box(
            "config-conflict",
            tr("ui.project.conflict"),
            cx,
            reload,
            move |this, window, cx| {
                if let Some(d) = this.settings.detail.as_mut() {
                    d.conflict = None;
                }
                save(this, over.clone(), window, cx)
            },
        ));
    }
    match d.mode {
        ViewMode::Form => {
            panel = panel.child(project_form::render_fields(
                &d.form,
                FormTarget::Edit,
                &d.diagnostics,
                &d.repos,
                cx,
            ));
            let unplaced = project_form::unplaced(&d.diagnostics);
            if !unplaced.is_empty() {
                panel = panel.child(view_switch::diagnostics_list(&unplaced));
            }
        }
        ViewMode::Yaml => {
            if d.yaml_generated {
                panel = panel.child(muted(tr("ui.project.yaml_generated")));
            }
            panel = panel.child(Editor::new(&d.yaml).h(px(380.)));
            if let Some(e) = &d.yaml_error {
                panel = panel.child(field_error(e.clone()));
            }
            if !d.diagnostics.is_empty() {
                panel = panel.child(view_switch::diagnostics_list(&d.diagnostics));
            }
        }
    }
    if !d.warnings.is_empty() {
        panel = panel.child(view_switch::diagnostics_list(&d.warnings));
    }
    if let Some(e) = &d.error {
        panel = panel.child(field_error(e.clone()));
    }
    panel.child(save_bar(d, cx))
}

fn prompt_card(d: &Detail, cx: &mut Context<Shell>) -> Div {
    let dirty = d.prompt_dirty(cx);
    let mut panel = card().p_5().gap_3().child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(icon(AppIcon::FileRead, ICON).text_color(c(theme::TEXT_SUBTLE)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .child(section_label(tr("ui.project.prompt")))
                    .child(mono_meta(
                        d.file
                            .as_ref()
                            .map(|f| f.prompt.path.display().to_string())
                            .unwrap_or_default(),
                    )),
            ),
    );
    panel = panel.child(muted(tr("ui.project.prompt_help")));
    if let Some(conflict) = &d.prompt_conflict {
        let over = conflict.current.clone();
        panel = panel.child(conflict_box(
            "prompt-conflict",
            tr("ui.project.conflict_prompt"),
            cx,
            reload,
            move |this, window, cx| {
                if let Some(d) = this.settings.detail.as_mut() {
                    d.prompt_conflict = None;
                }
                save_prompt(this, Some(over.clone()), window, cx)
            },
        ));
    }
    panel = panel.child(Textarea::new(&d.prompt));
    if let Some(e) = &d.prompt_error {
        panel = panel.child(field_error(e.clone()));
    }
    let mut bar = div().flex().items_center().gap_2();
    if d.prompt_saving {
        bar = bar.child(muted(tr("ui.project.saving")));
    } else if d.prompt_saved_at.is_some_and(|t| t.elapsed() < SAVED_FOR) && !dirty {
        bar = bar.child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .text_size(px(theme::TEXT_SECONDARY))
                .text_color(c(theme::SUCCESS_TEXT))
                .child(icon(AppIcon::CircleCheck, 14.))
                .child(tr("ui.project.saved")),
        );
    } else if dirty {
        bar = bar.child(muted(tr("ui.project.unsaved")));
    }
    bar = bar.child(div().flex_1());
    let cancel = button("prompt-cancel", tr("ui.project.cancel"), BtnKind::Secondary);
    let save = button_with_icon(
        "prompt-save",
        AppIcon::Save,
        tr("ui.project.prompt_save"),
        BtnKind::Secondary,
    );
    let bar = if dirty && !d.prompt_saving {
        bar.child(
            cancel.on_click(cx.listener(|this, _, window, cx| cancel_prompt(this, window, cx))),
        )
        .child(
            save.on_click(cx.listener(|this, _, window, cx| save_prompt(this, None, window, cx))),
        )
    } else {
        bar.child(disabled(cancel)).child(disabled(save))
    };
    panel.child(bar)
}

fn agents_card(d: &Detail, cx: &mut Context<Shell>) -> Div {
    let mut panel = card().p_5().gap_2().child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(icon(AppIcon::Agent, ICON).text_color(c(theme::TEXT_SUBTLE)))
            .child(div().flex_1().child(section_label(tr("ui.project.agents"))))
            .child(
                button_with_icon(
                    "project-agents-manage",
                    AppIcon::External,
                    tr("ui.project.agents_manage"),
                    BtnKind::Ghost,
                )
                .on_click(cx.listener(|this, _, window, cx| this.go(Route::Agents, window, cx))),
            ),
    );
    if d.agents.is_empty() {
        return panel.child(muted(tr("ui.project.agents_none")));
    }
    for agent in &d.agents {
        let model = match &agent.model {
            Some(m) => format!("{} · {m}", agent.harness),
            None => agent.harness.clone(),
        };
        panel = panel.child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .py_1()
                .child(
                    div()
                        .w(px(180.))
                        .flex_none()
                        .font_weight(FontWeight::MEDIUM)
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(agent.name.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(model),
                )
                .child(tag(
                    tr(crate::viewmodel::scope_key(agent.scope)),
                    crate::viewmodel::TagKind::Run,
                )),
        );
    }
    panel
}

/// The numbers of the project: what runs, what waits for the human, its repositories and how
/// far they are from their upstream. A count at zero is left out (the limit of agents lives in
/// the form below).
fn stats(shell: &Shell, d: &Detail) -> Div {
    let count = |wanted: &[ExecutionStatus]| {
        shell
            .store
            .tasks
            .iter()
            .filter(|t| t.project == d.id && t.status.is_some_and(|s| wanted.contains(&s)))
            .count()
    };
    let running = count(&[ExecutionStatus::Running]);
    let waiting = count(&[
        ExecutionStatus::WaitingAnswer,
        ExecutionStatus::WaitingReview,
    ]);
    let ahead: u32 = d.repos.iter().filter_map(|r| r.ahead).sum();
    let behind: u32 = d.repos.iter().filter_map(|r| r.behind).sum();
    let stat = |value: SharedString, label: SharedString| {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(120.))
            .p_3()
            .child(
                div()
                    .text_size(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(value),
            )
            .child(muted(label))
    };
    let mut strip = card().flex_row().flex_wrap();
    if running > 0 {
        strip = strip.child(stat(
            running.to_string().into(),
            tr("ui.project.stat_running"),
        ));
    }
    if waiting > 0 {
        strip = strip.child(stat(
            waiting.to_string().into(),
            trn("ui.project.stat_waiting_you", waiting),
        ));
    }
    strip = strip.child(stat(
        d.repos.len().to_string().into(),
        trn("ui.project.stat_repos", d.repos.len()),
    ));
    let sync: SharedString = match (ahead, behind) {
        (0, 0) => tr("ui.project.stat_sync_none"),
        (a, 0) => trn("ui.project.stat_ahead", a),
        (0, b) => trn("ui.project.stat_behind", b),
        (a, b) => trf(
            "ui.project.stat_ahead_behind",
            &[("ahead", a.to_string()), ("behind", b.to_string())],
        ),
    };
    strip.child(stat(sync, tr("ui.project.stat_sync")))
}

fn render_detail(shell: &mut Shell, cx: &mut Context<Shell>) -> Div {
    let Some(d) = shell.settings.detail.as_ref() else {
        return page();
    };
    let Some(file) = &d.file else {
        let mut page = page().child(page_title(d.id.to_string()));
        page = match &d.error {
            Some(e) => page.child(field_error(e.clone())),
            None => page.child(muted(tr("ui.project.loading"))),
        };
        return page;
    };
    let folder = file.path.parent().map(|p| p.to_path_buf());
    let mut actions = div().flex().items_center().gap_1();
    if let Some(dir) = folder.clone() {
        actions = actions.child(
            icon_button(
                "project-open-folder",
                AppIcon::FolderOpen,
                tr("ui.project.open_folder"),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(move |_, _, _, cx| cx.open_with_system(&dir))),
        );
    }
    actions = actions
        .child(
            icon_button(
                "project-reload",
                AppIcon::Refresh,
                tr("ui.project.reload"),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                if has_unsaved(this, cx) {
                    if let Some(d) = this.settings.detail.as_mut() {
                        d.conflict = Some(Conflict { current: None });
                    }
                    cx.notify();
                } else {
                    reload(this, window, cx)
                }
            })),
        )
        .child(
            icon_button(
                "project-remove",
                AppIcon::Trash,
                tr("ui.project.remove"),
                IconBtnKind::Danger,
            )
            .on_click(cx.listener(|this, _, _, cx| open_remove(this, cx))),
        );
    let header = div()
        .flex()
        .items_start()
        .gap_3()
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(theme::TEXT_PAGE_TITLE))
                        .font_weight(FontWeight::SEMIBOLD)
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(if file.config.name.is_empty() {
                            d.id.to_string()
                        } else {
                            file.config.name.clone()
                        }),
                )
                .child(mono_meta(match &folder {
                    Some(dir) => format!("{} · {}", d.id, dir.display()),
                    None => d.id.to_string(),
                })),
        )
        .child(actions);
    page()
        .child(header)
        .child(stats(shell, d))
        .child(config_card(d, cx))
        .child(agents_card(d, cx))
        .child(prompt_card(d, cx))
        .child(project_learned::render(shell, cx))
        .child(machine_card(cx))
}

pub fn render(shell: &mut Shell, _window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let page = if shell.settings.create.is_some() {
        render_create(shell, cx)
    } else if shell.project.is_some() {
        render_detail(shell, cx)
    } else {
        render_list(shell, cx)
    };
    // "Projects | This machine": both kinds of settings live under the same nav entry.
    let page = div()
        .w_full()
        .max_w(px(PAGE_WIDTH))
        .flex()
        .flex_col()
        .child(
            div()
                .px_6()
                .pt_6()
                .child(settings_tabs(SettingsTab::Projects, cx)),
        )
        .child(page.pt_4());
    let mut root = div().relative().size_full().child(scroll("settings", page));
    if shell.settings.guard.is_some() {
        root = root.child(guard_dialog(cx));
    }
    root.into_any_element()
}

/// Esc: closes the "unsaved changes" question (staying on the page). `true` when it closed.
pub fn close_dialog(shell: &mut Shell) -> bool {
    shell.settings.guard.take().is_some()
}
