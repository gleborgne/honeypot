//! Launch dialog: project (when the task has none), orchestration, work mode and repos of a new
//! execution. Opened by the "Launch" buttons of the board and of the task.

use gpui_kit::*;
use honeypot_core::{ProjectId, TaskId};

use crate::app::Shell;
use crate::client::*;
use crate::components::*;
use crate::i18n::{tr, trf};
use crate::store::Store;

pub struct LaunchDialog {
    pub task: TaskId,
    pub title: String,
    /// Projects of the task; the human picks one here when it has none.
    pub projects: Vec<ProjectId>,
    /// The projects to pick from, `(id, name)`; empty when the task already has one.
    pub choices: Vec<(ProjectId, String)>,
    pub orchestrations: Vec<String>,
    pub options: LaunchOptions,
    /// Repos of the projects with their checkbox.
    pub repos: Vec<(String, bool)>,
}

impl LaunchDialog {
    pub fn for_task(task: &TaskId, store: &Store) -> Self {
        let known = store.board_task(task);
        let recipe = store
            .task(task)
            .map(|t| t.orchestration.clone())
            .filter(|name| !name.is_empty());
        Self::new(
            task.clone(),
            known.map(|t| t.title.clone()).unwrap_or_default(),
            known.map(|t| t.projects.clone()).unwrap_or_default(),
            recipe,
            store,
        )
    }

    /// For a task the store does not know yet (just created). `recipe`: the one chosen first.
    pub fn new(
        task: TaskId,
        title: String,
        projects: Vec<ProjectId>,
        recipe: Option<String>,
        store: &Store,
    ) -> Self {
        let orchestrations: Vec<String> = store
            .client
            .orchestrations()
            .map(|list| list.into_iter().map(|o| o.id).collect())
            .unwrap_or_default();
        let orchestration = recipe
            .into_iter()
            .chain(crate::prefs::last_recipe())
            .find(|name| orchestrations.contains(name))
            .or_else(|| orchestrations.first().cloned())
            .unwrap_or_default();
        let choices = if projects.is_empty() {
            store
                .projects
                .iter()
                .map(|p| (p.id.clone(), p.label()))
                .collect()
        } else {
            vec![]
        };
        let mut dialog = Self {
            task,
            title,
            projects: vec![],
            choices,
            orchestrations,
            options: LaunchOptions {
                orchestration,
                mode: WorkMode::Worktree,
                repos: vec![],
            },
            repos: vec![],
        };
        dialog.set_projects(projects, store);
        dialog
    }

    fn set_projects(&mut self, projects: Vec<ProjectId>, store: &Store) {
        self.repos = store
            .projects
            .iter()
            .filter(|p| projects.contains(&p.id))
            .flat_map(|p| p.repos.iter().map(|r| (r.clone(), true)))
            .collect();
        self.projects = projects;
    }

    /// Everything a launch needs is chosen.
    pub fn ready(&self) -> bool {
        !self.projects.is_empty() && !self.options.orchestration.is_empty()
    }

    /// Options as the service wants them: only the checked repos.
    pub fn final_options(&self) -> LaunchOptions {
        LaunchOptions {
            repos: self
                .repos
                .iter()
                .filter(|(_, on)| *on)
                .map(|(name, _)| name.clone())
                .collect(),
            ..self.options.clone()
        }
    }
}

/// Links the chosen project when the task had none, then starts the run and shows the task.
fn go(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if !shell.launch.as_ref().is_some_and(LaunchDialog::ready) {
        return;
    }
    let Some(dialog) = shell.launch.take() else {
        return;
    };
    let options = dialog.final_options();
    crate::prefs::set_last_recipe(&options.orchestration);
    let link = (!dialog.choices.is_empty()).then(|| dialog.projects.clone());
    let task = dialog.task.clone();
    shell.call(
        window,
        cx,
        move |client| {
            if let Some(projects) = link {
                client.link_projects(&task, projects)?;
            }
            client.start_execution(&task, options)
        },
        move |this, _, window, cx| this.open_task(&dialog.task, window, cx),
    );
    cx.notify();
}

pub fn render(shell: &mut Shell, cx: &mut Context<Shell>) -> AnyElement {
    let Some(dialog) = shell.launch.as_ref() else {
        return div().into_any_element();
    };
    let mut projects = div().flex().flex_wrap().gap_2();
    for (id, name) in &dialog.choices {
        let pick = id.clone();
        projects = projects.child(
            choice(
                format!("launch-project-{id}"),
                name.clone(),
                dialog.projects.contains(id),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(d) = this.launch.as_mut() {
                    d.set_projects(vec![pick.clone()], &this.store);
                }
                cx.notify();
            })),
        );
    }
    let ask_project = !dialog.choices.is_empty();
    let has_repos = !dialog.repos.is_empty();
    let ready = dialog.ready();
    let mut orchestrations = div().flex().flex_wrap().gap_2();
    for name in &dialog.orchestrations {
        let pick = name.clone();
        orchestrations = orchestrations.child(
            choice(
                format!("launch-orch-{name}"),
                name.clone(),
                dialog.options.orchestration == *name,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(d) = this.launch.as_mut() {
                    d.options.orchestration = pick.clone();
                }
                cx.notify();
            })),
        );
    }
    let mode = |id: &'static str, key: &'static str, value: WorkMode, cx: &mut Context<Shell>| {
        choice(id, tr(key), dialog.options.mode == value).on_click(cx.listener(
            move |this, _, _, cx| {
                if let Some(d) = this.launch.as_mut() {
                    d.options.mode = value;
                }
                cx.notify();
            },
        ))
    };
    let modes = div()
        .flex()
        .gap_2()
        .child(mode(
            "launch-worktree",
            "ui.mode.worktree",
            WorkMode::Worktree,
            cx,
        ))
        .child(mode(
            "launch-branch",
            "ui.mode.current_branch",
            WorkMode::CurrentBranch,
            cx,
        ));
    let mut repos = div().flex().flex_wrap().gap_2();
    for (ix, (name, on)) in dialog.repos.iter().enumerate() {
        repos = repos.child(
            choice(("launch-repo", ix), name.clone(), *on).on_click(cx.listener(
                move |this, _, _, cx| {
                    if let Some(d) = this.launch.as_mut() {
                        d.repos[ix].1 = !d.repos[ix].1;
                    }
                    cx.notify();
                },
            )),
        );
    }
    let title = trf("ui.launch.title", &[("title", dialog.title.clone())]);
    let panel = modal_panel(520.)
        .child(dialog_title(
            title,
            dialog_close("launch-x", true).on_click(cx.listener(|this, _, _, cx| {
                this.launch = None;
                cx.notify();
            })),
        ))
        .children(ask_project.then(|| {
            field(
                tr("ui.launch.project"),
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(projects)
                    .child(muted(tr("ui.launch.project_hint"))),
            )
        }))
        .child(field(tr("ui.launch.orchestration"), orchestrations))
        .child(field(tr("ui.launch.mode"), modes))
        .children(has_repos.then(|| field(tr("ui.launch.repos"), repos)))
        .child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(
                    button("launch-cancel", tr("ui.common.cancel"), BtnKind::Secondary).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.launch = None;
                            cx.notify();
                        }),
                    ),
                )
                .child({
                    let go_button = button_with_icon(
                        "launch-go",
                        AppIcon::Play,
                        tr("ui.launch.confirm"),
                        BtnKind::Primary,
                    );
                    if ready {
                        go_button.on_click(cx.listener(|this, _, window, cx| go(this, window, cx)))
                    } else {
                        disabled(go_button)
                    }
                }),
        );
    modal("launch-scrim", panel)
}

fn field(label: impl Into<SharedString>, content: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(section_label(label))
        .child(content)
}
