//! The fields of `project.yaml` as a form: name, concurrency and repositories. Used to create a
//! project and to edit one. The keys the form does not show travel untouched in `other`.
//!
//! Errors come from the service's diagnostics (`invalid_config`) and are put next to the field
//! they name; what names no field is listed under the form.

use std::collections::BTreeMap;

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::*;
use serde_json::{Map, Value};

use crate::app::Shell;
use honeypot_client::config::{ConfigDiagnostic, ProjectConfigDraft, RepoDraft, RepoStatus};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::theme::{self, c};

/// One repository line of the form.
pub struct RepoRow {
    key: usize,
    name: Entity<InputState>,
    path: Entity<InputState>,
    setup: Entity<InputState>,
    /// Named checks of the repository (not edited here, kept as they are).
    checks: BTreeMap<String, String>,
}

pub struct ProjectForm {
    pub name: Entity<InputState>,
    /// What the project is for.
    pub description: Entity<InputState>,
    /// The folder name under `projects/` (creation only; empty = from the name).
    pub id: Entity<InputState>,
    pub max_agents: Entity<InputState>,
    repos: Vec<RepoRow>,
    next_key: usize,
    /// Keys of the file the form does not show (permissions, agent overrides...).
    pub other: Map<String, Value>,
}

/// A text input that redraws the screen when it changes (the Save button follows the edits).
pub fn text_input(
    placeholder: SharedString,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Entity<InputState> {
    let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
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

pub fn set_text(
    input: &Entity<InputState>,
    text: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let text: SharedString = text.into();
    input.update(cx, |state, cx| state.set_value(text, window, cx));
}

fn value(input: &Entity<InputState>, cx: &App) -> String {
    input.read(cx).value().trim().to_owned()
}

impl ProjectForm {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        Self {
            name: text_input(tr("ui.project.name_placeholder"), window, cx),
            description: text_input(tr("ui.project.description_placeholder"), window, cx),
            id: text_input(tr("ui.project.id_placeholder"), window, cx),
            max_agents: text_input(tr("ui.project.max_agents_placeholder"), window, cx),
            repos: Vec::new(),
            next_key: 0,
            other: Map::new(),
        }
    }

    /// A blank form for a new project, with one empty repository line.
    pub fn blank(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let mut form = Self::new(window, cx);
        form.add_repo(RepoDraft::default(), window, cx);
        form
    }

    pub fn add_repo(&mut self, repo: RepoDraft, window: &mut Window, cx: &mut Context<Shell>) {
        let row = RepoRow {
            key: self.next_key,
            name: text_input(tr("ui.project.repo_name_placeholder"), window, cx),
            path: text_input(tr("ui.project.repo_path_placeholder"), window, cx),
            setup: text_input(tr("ui.project.repo_setup_placeholder"), window, cx),
            checks: repo.checks,
        };
        self.next_key += 1;
        set_text(&row.name, repo.name, window, cx);
        set_text(&row.path, repo.path, window, cx);
        set_text(&row.setup, repo.setup.unwrap_or_default(), window, cx);
        self.repos.push(row);
    }

    pub fn remove_repo(&mut self, key: usize) {
        self.repos.retain(|r| r.key != key);
    }

    /// Puts a draft in the fields (a file read, or YAML parsed).
    pub fn fill(
        &mut self,
        draft: &ProjectConfigDraft,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        set_text(&self.name, draft.name.clone(), window, cx);
        let about = draft.description.clone().unwrap_or_default();
        set_text(&self.description, about, window, cx);
        set_text(
            &self.max_agents,
            draft.max_agents.map(|n| n.to_string()).unwrap_or_default(),
            window,
            cx,
        );
        self.repos.clear();
        for repo in &draft.repos {
            self.add_repo(repo.clone(), window, cx);
        }
        self.other = draft.other.clone();
    }

    /// The folder picked for a repository: its path, and its name when the line has none.
    pub fn set_repo_folder(
        &mut self,
        key: usize,
        path: &std::path::Path,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        let Some(row) = self.repos.iter().find(|r| r.key == key) else {
            return;
        };
        set_text(&row.path, path.display().to_string(), window, cx);
        if value(&row.name, cx).is_empty()
            && let Some(name) = path.file_name()
        {
            set_text(&row.name, name.to_string_lossy().to_string(), window, cx);
        }
    }

    /// The draft the fields describe. `None`: the concurrency is not a number (said next to it).
    pub fn draft(&self, cx: &App) -> Option<ProjectConfigDraft> {
        let max = value(&self.max_agents, cx);
        let max_agents = if max.is_empty() {
            None
        } else {
            Some(max.parse::<u32>().ok()?)
        };
        Some(ProjectConfigDraft {
            name: value(&self.name, cx),
            description: Some(value(&self.description, cx)).filter(|d| !d.is_empty()),
            repos: self
                .repos
                .iter()
                .map(|r| {
                    let setup = value(&r.setup, cx);
                    RepoDraft {
                        name: value(&r.name, cx),
                        path: value(&r.path, cx),
                        setup: (!setup.is_empty()).then_some(setup),
                        checks: r.checks.clone(),
                    }
                })
                .collect(),
            max_agents,
            other: self.other.clone(),
        })
    }

    /// Something was typed (for the guard of a form never saved).
    pub fn touched(&self, cx: &App) -> bool {
        !value(&self.name, cx).is_empty()
            || !value(&self.description, cx).is_empty()
            || !value(&self.id, cx).is_empty()
            || !value(&self.max_agents, cx).is_empty()
            || self
                .repos
                .iter()
                .any(|r| !value(&r.name, cx).is_empty() || !value(&r.path, cx).is_empty())
    }

    pub fn id_value(&self, cx: &App) -> Option<String> {
        Some(value(&self.id, cx)).filter(|s| !s.is_empty())
    }

    pub fn max_agents_invalid(&self, cx: &App) -> bool {
        self.draft(cx).is_none()
    }
}

/// Which form the screen shows: the creation one or the edition one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormTarget {
    Create,
    Edit,
}

/// The field a diagnostic belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Field {
    Name,
    MaxAgents,
    /// The name of a repository line: the first empty one, or the one named so (duplicate).
    RepoName(Option<String>),
    RepoPath(String),
}

fn field_of(d: &ConfigDiagnostic) -> Option<Field> {
    let arg = |k: &str| d.args.get(k).cloned().unwrap_or_default();
    match d.key.as_str() {
        "config.diag.empty_field" => {
            let field = arg("field");
            if field == "name" {
                Some(Field::Name)
            } else if field == "repos.name" {
                Some(Field::RepoName(None))
            } else {
                field
                    .strip_prefix("repos.")
                    .and_then(|rest| rest.strip_suffix(".path"))
                    .map(|repo| Field::RepoPath(repo.to_owned()))
            }
        }
        "config.diag.max_agents_zero" => Some(Field::MaxAgents),
        "config.diag.duplicate_repo" => Some(Field::RepoName(Some(arg("name")))),
        _ => None,
    }
}

/// The diagnostics no field shows (YAML errors, warnings about agents...).
pub fn unplaced(diagnostics: &[ConfigDiagnostic]) -> Vec<ConfigDiagnostic> {
    diagnostics
        .iter()
        .filter(|d| field_of(d).is_none())
        .cloned()
        .collect()
}

fn errors_for(diagnostics: &[ConfigDiagnostic], field: &Field) -> Vec<String> {
    diagnostics
        .iter()
        .filter(|d| field_of(d).as_ref() == Some(field))
        .map(ConfigDiagnostic::text)
        .collect()
}

pub fn field_error(message: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_center()
        .gap_1()
        .text_size(theme::text_meta())
        .text_color(c(theme::DANGER))
        .child(icon(AppIcon::Failure, 12.))
        .child(message.into())
}

/// A labelled field, with its help and its errors under it.
pub fn labelled(
    label: SharedString,
    help: Option<SharedString>,
    control: impl IntoElement,
    errors: Vec<SharedString>,
) -> Div {
    let mut col = div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_size(theme::text_secondary())
                .font_weight(FontWeight::MEDIUM)
                .child(label),
        )
        .child(control);
    if let Some(help) = help {
        col = col.child(
            div()
                .text_size(theme::text_meta())
                .text_color(c(theme::TEXT_SUBTLE))
                .child(help),
        );
    }
    for e in errors {
        col = col.child(field_error(e));
    }
    col
}

/// One line of git state of a repository: branch, uncommitted files, ahead / behind.
fn repo_status_line(status: &RepoStatus) -> Div {
    let meta = |text: SharedString| {
        div()
            .text_size(theme::text_meta())
            .text_color(c(theme::TEXT_SUBTLE))
            .child(text)
    };
    let mut line = div().flex().items_center().gap_3();
    if !status.exists {
        return line.child(field_error(tr("ui.project.repo_missing")));
    }
    if !status.git {
        return line.child(meta(tr("ui.project.repo_not_git")));
    }
    if let Some(branch) = &status.branch {
        line = line.child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .text_size(theme::text_meta())
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(icon(AppIcon::Branch, 12.))
                .child(div().font_family(theme::mono()).child(branch.clone())),
        );
    }
    match status.dirty {
        Some(0) => line = line.child(meta(tr("ui.project.repo_clean"))),
        Some(n) => {
            line = line.child(
                div()
                    .text_size(theme::text_meta())
                    .text_color(c(theme::ACCENT_TEXT_ON_SOFT))
                    .child(trn("ui.project.repo_dirty", n)),
            )
        }
        None => {}
    }
    if let (Some(ahead), Some(behind)) = (status.ahead, status.behind)
        && (ahead > 0 || behind > 0)
    {
        line = line.child(meta(trf(
            "ui.project.repo_ahead_behind",
            &[("ahead", ahead.to_string()), ("behind", behind.to_string())],
        )));
    }
    line
}

/// Opens the folder picker for a repository line.
fn pick_folder(target: FormTarget, key: usize, window: &mut Window, cx: &mut Context<Shell>) {
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(tr("ui.project.repo_pick")),
    });
    cx.spawn_in(window, async move |this, cx| {
        let Ok(Ok(Some(paths))) = chosen.await else {
            return;
        };
        let Some(path) = paths.into_iter().next() else {
            return;
        };
        let _ = this.update_in(cx, |shell, window, cx| {
            if let Some(form) = super::settings::form_mut(shell, target) {
                form.set_repo_folder(key, &path, window, cx);
            }
            cx.notify();
        });
    })
    .detach();
}

/// The fields. `status`: the git state of the repositories, by name (edition only).
pub fn render_fields(
    form: &ProjectForm,
    target: FormTarget,
    diagnostics: &[ConfigDiagnostic],
    status: &[RepoStatus],
    cx: &mut Context<Shell>,
) -> Div {
    let errs = |field: Field| -> Vec<SharedString> {
        errors_for(diagnostics, &field)
            .into_iter()
            .map(SharedString::from)
            .collect()
    };
    let mut max_errors = errs(Field::MaxAgents);
    if form.max_agents_invalid(cx) {
        max_errors.push(tr("ui.project.max_agents_number"));
    }
    let mut col = div().flex().flex_col().gap_4().child(
        div()
            .flex()
            .gap_4()
            .child(div().flex_1().child(labelled(
                tr("ui.project.name"),
                Some(tr("ui.project.name_help")),
                Input::new(&form.name).aria_label(tr("ui.project.name")),
                errs(Field::Name),
            )))
            .child(div().w(px(200.)).flex_none().child(labelled(
                tr("ui.project.max_agents"),
                Some(tr("ui.project.max_agents_help")),
                Input::new(&form.max_agents).aria_label(tr("ui.project.max_agents")),
                max_errors,
            ))),
    );

    let label = tr("ui.project.description");
    col = col.child(labelled(
        label.clone(),
        Some(tr("ui.project.description_help")),
        Input::new(&form.description).aria_label(label),
        vec![],
    ));

    // Repositories.
    let first_empty_name = form
        .repos
        .iter()
        .find(|r| value(&r.name, cx).is_empty())
        .map(|r| r.key);
    let mut repos = div().flex().flex_col().gap_2().child(
        div()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(theme::text_secondary())
                            .font_weight(FontWeight::MEDIUM)
                            .child(tr("ui.project.repos")),
                    )
                    .child(
                        div()
                            .text_size(theme::text_meta())
                            .text_color(c(theme::TEXT_SUBTLE))
                            .child(tr("ui.project.repos_help")),
                    ),
            )
            .child(
                button_with_icon(
                    SharedString::from(format!("repo-add-{target:?}")),
                    AppIcon::Plus,
                    tr("ui.project.repo_add"),
                    BtnKind::Secondary,
                )
                .flex_none()
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(form) = super::settings::form_mut(this, target) {
                        form.add_repo(RepoDraft::default(), window, cx);
                    }
                    cx.notify();
                })),
            ),
    );
    if form.repos.is_empty() {
        repos = repos.child(
            div()
                .p_3()
                .rounded(theme::radius_small())
                .border_1()
                .border_dashed()
                .border_color(c(theme::BORDER_STRONG))
                .text_size(theme::text_secondary())
                .text_color(c(theme::TEXT_SUBTLE))
                .child(tr("ui.project.repos_empty")),
        );
    }
    for row in &form.repos {
        let key = row.key;
        let name = value(&row.name, cx);
        let mut name_errors = errs(Field::RepoName(Some(name.clone())));
        if first_empty_name == Some(key) {
            name_errors.extend(errs(Field::RepoName(None)));
        }
        let path_errors = errs(Field::RepoPath(name.clone()));
        let mut block = div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded(theme::radius_small())
            .bg(c(theme::SURFACE_SOFT))
            .border_1()
            .border_color(c(theme::BORDER))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .child(div().w(px(180.)).flex_none().child(labelled(
                        tr("ui.project.repo_name"),
                        None,
                        Input::new(&row.name),
                        name_errors,
                    )))
                    .child(
                        div().flex_1().min_w_0().child(labelled(
                            tr("ui.project.repo_path"),
                            None,
                            div()
                                .flex()
                                .gap_1()
                                .child(div().flex_1().min_w_0().child(Input::new(&row.path)))
                                .child(
                                    icon_button(
                                        SharedString::from(format!("repo-pick-{target:?}-{key}")),
                                        AppIcon::FolderOpen,
                                        tr("ui.project.repo_pick"),
                                        IconBtnKind::Ghost,
                                    )
                                    .size(px(32.))
                                    .border_1()
                                    .border_color(c(theme::BORDER_STRONG))
                                    .on_click(cx.listener(
                                        move |_, _, window, cx| {
                                            pick_folder(target, key, window, cx)
                                        },
                                    )),
                                ),
                            path_errors,
                        )),
                    )
                    .child(
                        div().pt(px(28.)).child(
                            icon_button(
                                SharedString::from(format!("repo-remove-{target:?}-{key}")),
                                AppIcon::Trash,
                                tr("ui.project.repo_remove"),
                                IconBtnKind::Danger,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if let Some(form) = super::settings::form_mut(this, target) {
                                        form.remove_repo(key);
                                    }
                                    cx.notify();
                                },
                            )),
                        ),
                    ),
            )
            .child(labelled(
                tr("ui.project.repo_setup"),
                Some(tr("ui.project.repo_setup_help")),
                Input::new(&row.setup),
                vec![],
            ));
        if let Some(status) = status.iter().find(|s| s.name == name) {
            block = block.child(repo_status_line(status));
        }
        repos = repos.child(block);
    }
    col = col.child(repos);

    // Keys of the file the form does not show: said, so nothing looks lost.
    if !form.other.is_empty() {
        let keys: Vec<String> = form.other.keys().cloned().collect();
        col = col.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_size(theme::text_meta())
                .text_color(c(theme::TEXT_SUBTLE))
                .child(icon(AppIcon::YamlView, 12.))
                .child(trf("ui.project.other_keys", &[("keys", keys.join(", "))])),
        );
    }
    col
}
