//! Launch dialog: projects (when the task covers none), who does it, work mode and repos of a new
//! execution. Opened by the "Launch" buttons of the board and of the task.

use std::collections::HashSet;
use std::sync::Arc;

use gpui_kit::*;
use honeypot_config::single_agent;
use honeypot_core::{ProjectId, TaskId};

use crate::app::Shell;
use crate::screens::launch_checks::{self, Start, Subject};
use crate::screens::new_task;
use crate::screens::pickers::{self, Place};
use crate::screens::{
    agent_review, catalog_kit::field_error, description, link_picker, points, repo_choice,
};
use crate::store::{Side, Store};
use honeypot_client::board::{BoardTask, TaskChange};
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};

/// The repos a run on `projects` can work in.
pub fn repos_of(store: &Side, projects: &[ProjectId]) -> Vec<String> {
    let covered = store.projects.iter().filter(|p| projects.contains(&p.id));
    covered.flat_map(|p| p.repos.iter().cloned()).collect()
}

/// What a launch says of its repos, without those left out: none listed means all of them.
pub fn repos_kept(all: &[String], without: &HashSet<String>) -> Vec<String> {
    let kept: Vec<String> = all
        .iter()
        .filter(|r| !without.contains(*r))
        .cloned()
        .collect();
    if kept.len() == all.len() {
        Vec::new()
    } else {
        kept
    }
}

pub struct LaunchDialog {
    pub task: TaskId,
    pub title: String,
    /// What the task is linked to; the human chooses it here when it covers no project.
    pub links: Links,
    /// The projects these links cover.
    pub projects: Vec<ProjectId>,
    /// The task had no project when the dialog opened: they are chosen here.
    pub ask_projects: bool,
    pub options: LaunchOptions,
    engine: Option<super::launch_engine::Fields>,
    pub(super) initial_model: Option<super::engine_picker::Pick>,
    /// Repos of the projects.
    repos: Vec<String>,
    /// Those left out of the run.
    without: HashSet<String>,
    /// Why the service refused the last try: the choices stay, to change one of them.
    refusal: Option<String>,
    /// The human picked the suggestion; it is saved with the launch.
    rename: Option<String>,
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
            known.map(BoardTask::links).unwrap_or_default(),
            recipe,
            store,
        )
    }

    /// Like [`Self::for_task`], with one agent chosen at first instead of a recipe.
    pub fn for_agent(task: &TaskId, store: &Store) -> Self {
        let mut dialog = Self::for_task(task, store);
        if single_agent(&dialog.options.orchestration).is_none() {
            let (agents, _) = pickers::launchers(store.at(task), dialog.projects.first());
            if let Some(agent) = agents.into_iter().next() {
                dialog.options.orchestration = agent.id;
            }
        }
        dialog
    }

    /// For a task the store does not know yet (just created). `recipe`: the one chosen first.
    pub fn new(
        task: TaskId,
        title: String,
        links: Links,
        recipe: Option<String>,
        store: &Store,
    ) -> Self {
        let mut dialog = Self {
            task,
            title,
            links: Links::default(),
            projects: vec![],
            ask_projects: false,
            engine: None,
            initial_model: None,
            options: LaunchOptions {
                points: vec![],
                orchestration: recipe.unwrap_or_default(),
                ..Default::default()
            },
            repos: vec![],
            without: HashSet::new(),
            refusal: None,
            rename: None,
        };
        dialog.set_links(links, store);
        dialog.ask_projects = dialog.projects.is_empty();
        dialog
    }

    fn set_links(&mut self, links: Links, store: &Store) {
        let side = store.at(&self.task);
        let projects = links.scope(&side.tree);
        self.repos = repos_of(side, &projects);
        self.without.clear();
        // What a project offers is its own: the choice stays when it exists there too.
        self.options.orchestration =
            pickers::chosen(side, &projects, Some(&self.options.orchestration)).unwrap_or_default();
        self.projects = projects;
        self.links = links;
    }

    /// Everything a launch needs is chosen.
    pub fn ready(&self) -> bool {
        !self.projects.is_empty() && !self.options.orchestration.is_empty()
    }

    /// A launch the service refused: the dialog opens with the same choices and the reason.
    pub fn refused(mut self, options: LaunchOptions, error: &ClientError) -> Self {
        let left_out = |repo: &&String| !options.repos.is_empty() && !options.repos.contains(repo);
        self.without = self.repos.iter().filter(left_out).cloned().collect();
        self.options = LaunchOptions {
            end: None,
            ..options
        };
        self.refusal = Some(error.to_string());
        self
    }

    fn subject(&self, shell: &Shell) -> Option<Subject> {
        Subject::new(
            Place::Launch,
            Some(&self.task),
            shell.machine_of(&self.task),
            &self.projects,
            Some(&self.options.orchestration),
            self.engine.as_ref().and_then(|e| e.harness),
            self.options.mode,
            repos_kept(&self.repos, &self.without),
        )
    }

    /// Options as the service wants them: only the ticked repos, and what the
    /// human said yes to.
    fn final_options(&self, start: &Start) -> LaunchOptions {
        LaunchOptions {
            repos: repos_kept(&self.repos, &self.without),
            end: start.end.clone(),
            code: start.code(),
            ..self.options.clone()
        }
    }
}

/// Links the chosen project when the task had none, then starts the run and shows the task.
/// Refused by the service: the dialog comes back as it was, with the reason.
fn go(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    start(shell, None, window, cx);
}

/// The same launch, planned for `at`.
pub fn later(shell: &mut Shell, at: &str, window: &mut Window, cx: &mut Context<Shell>) {
    start(shell, Some(at.to_owned()), window, cx);
}

fn start(shell: &mut Shell, at: Option<String>, window: &mut Window, cx: &mut Context<Shell>) {
    if !shell.launch.as_ref().is_some_and(LaunchDialog::ready) {
        return;
    }
    let subject = shell
        .launch
        .as_ref()
        .and_then(|dialog| dialog.subject(shell));
    let Some(start) = launch_checks::may_start(shell, subject.as_ref()) else {
        return;
    };
    // Read while the window still says which machine it is about.
    let review = shell.launch.as_ref().and_then(|dialog| {
        let (project, chosen) = (dialog.projects.first(), dialog.options.agent_review);
        agent_review::launch_answer(shell, Place::Launch, project, chosen)
    });
    let Some(mut dialog) = shell.launch.take() else {
        return;
    };
    // Created and launched a moment ago: a second run is not what is asked for.
    if new_task::is_launching(shell, &dialog.task) {
        dialog.refusal = Some(tr("ui.launch.on_its_way").to_string());
        shell.launch = Some(dialog);
        cx.notify();
        return;
    }
    shell.store.error = None;
    let mut options = dialog.final_options(&start);
    options.engine = dialog.engine.as_ref().and_then(|e| e.choice(cx));
    if at.is_some() && options.engine.is_some() {
        dialog.refusal = Some(tr("ui.launch.schedule_defaults").to_string());
        shell.launch = Some(dialog);
        cx.notify();
        return;
    }
    options.agent_review = review;
    options.points = points::included(shell, &dialog.task);
    crate::prefs::set_last_recipe(&options.orchestration);
    let link = dialog.ask_projects.then(|| dialog.links.clone());
    let rename = dialog.rename.clone();
    let task = dialog.task.clone();
    let from = shell.route.clone();
    description::spawn_on(
        Arc::clone(&shell.store.at(&task).client),
        window,
        cx,
        move |client| {
            start.leave(client, || {
                if let Some(links) = link {
                    client.link_task(&task, links)?;
                }
                if let Some(title) = rename {
                    client.change_task(
                        &task,
                        TaskChange {
                            title: Some(title),
                            ..TaskChange::default()
                        },
                    )?;
                }
                match at {
                    Some(at) => client.schedule_task(&task, &at, options),
                    None => client.start_execution(&task, options).map(|_| ()),
                }
            })
        },
        move |this, result, window, cx| {
            match result {
                Ok(_) => {
                    this.checks.done();
                    // Gone elsewhere meanwhile, the person stays there.
                    if this.route == from {
                        this.open_task(&dialog.task, window, cx);
                    }
                }
                // Another launch was opened meanwhile: it stays, the banner says the reason.
                Err(error) if this.launch.is_some() => this.store.error = Some(error.into()),
                Err(error) => {
                    dialog.refusal = Some(error.to_string());
                    this.launch = Some(dialog);
                }
            }
            cx.notify();
        },
    );
    cx.notify();
}

fn set_links(shell: &mut Shell, links: Links, _: &mut Window, _: &mut Context<Shell>) {
    if let Some(dialog) = shell.launch.as_mut() {
        dialog.set_links(links, &shell.store);
    }
}

fn pick(shell: &mut Shell, id: String, _: &mut Window, _: &mut Context<Shell>) {
    if let Some(dialog) = shell.launch.as_mut() {
        dialog.options.orchestration = id;
    }
}

pub(super) fn title_suggestion(
    shell: &Shell,
    task: &BoardTask,
    title: &str,
    projects: &[ProjectId],
) -> Option<String> {
    let first = task.points.first()?;
    honeypot_view::task_title::suggested_title(
        &task.id,
        title,
        projects,
        &first.text,
        &shell.store.board,
    )
}

pub(super) fn title_button(
    title: String,
    id: &'static str,
    cx: &mut Context<Shell>,
    accept: impl Fn(&mut Shell, String, &mut Window, &mut Context<Shell>) + 'static,
) -> Stateful<Div> {
    button(
        id,
        trf("ui.launch.use_title", &[("title", title.clone())]),
        BtnKind::Secondary,
    )
    .on_click(cx.listener(move |shell, _, window, cx| {
        accept(shell, title.clone(), window, cx);
        cx.notify();
    }))
}

pub fn render(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    fn access(shell: &mut Shell) -> Option<&mut Option<super::launch_engine::Fields>> {
        Some(&mut shell.launch.as_mut()?.engine)
    }
    if let Some(d) = &shell.launch {
        let (scope, id) = (d.projects.clone(), d.options.orchestration.clone());
        super::launch_engine::sync(shell, Place::Launch, &scope, Some(&id), access, window, cx);
        if let Some(dialog) = &mut shell.launch
            && let Some(fields) = &mut dialog.engine
            && let Some(pick) = dialog.initial_model.take()
        {
            fields.pick(pick, window, cx);
        }
    }
    let Some(dialog) = shell.launch.as_ref() else {
        return div().into_any_element();
    };
    let projects = link_picker::chips(shell, Place::Launch, &dialog.links, set_links, cx);
    let ask_project = dialog.ask_projects;
    let has_repos = dialog.repos.len() > 1;
    let known = shell.store.board_task(&dialog.task);
    let notes = known.map_or_else(Vec::new, |task| launch_checks::start_notes(shell, task));
    let subject = dialog.subject(shell);
    let (checks, open) = launch_checks::view(shell, subject.as_ref(), cx);
    let ready = dialog.ready() && !known.is_some_and(|task| task.blocked) && open;
    let chosen = Some(dialog.options.orchestration.as_str()).filter(|id| !id.is_empty());
    let picker = div().flex().child(pickers::launcher_picker(
        shell,
        Place::Launch,
        &dialog.projects,
        chosen,
        pick,
        cx,
    ));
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
    fn without(shell: &mut Shell) -> Option<&mut HashSet<String>> {
        Some(&mut shell.launch.as_mut()?.without)
    }
    let repos = repo_choice::choices("launch-repo", &dialog.repos, &dialog.without, without, cx);
    let review = agent_review::launch_option(
        shell,
        Place::Launch,
        dialog.projects.first(),
        dialog.options.agent_review,
        |shell, on| {
            if let Some(dialog) = shell.launch.as_mut() {
                dialog.options.agent_review = Some(on);
            }
        },
        cx,
    );
    let refusal = dialog.refusal.clone().map(field_error);
    let chosen_title = dialog.rename.as_ref().unwrap_or(&dialog.title);
    let title = trf("ui.launch.title", &[("title", chosen_title.clone())]);
    let suggestion = known
        .and_then(|task| title_suggestion(shell, task, chosen_title, &dialog.projects))
        .map(|title| {
            title_button(title, "launch-suggested-title", cx, |shell, title, _, _| {
                if let Some(dialog) = shell.launch.as_mut() {
                    dialog.rename = Some(title);
                }
            })
        });
    // In a low window the choices scroll: the refusal and the buttons always show.
    let choices = div()
        .id("launch-choices")
        .flex()
        .flex_col()
        .flex_shrink_1()
        .min_h_0()
        .gap_4()
        // What scrolls is cut at its edge: room for the ring of the keyboard.
        .mx(px(-6.))
        .px(px(6.))
        .overflow_y_scroll()
        .children(suggestion)
        .children(
            known
                .and_then(|task| points::list(shell, task, cx))
                .map(|list| field(tr("ui.points.title"), list)),
        )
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
        .child(field(tr("ui.launch.orchestration"), picker))
        .children(dialog.engine.as_ref().map(|e| {
            super::launch_engine::render(
                shell,
                Some(e),
                super::engine_fields::ModelPlace::Launch,
                access,
                cx,
            )
        }))
        .child(field(tr("ui.launch.mode"), modes))
        .children(has_repos.then(|| field(tr("ui.launch.repos"), repos)))
        .children(review)
        // A dependency is why "Launch" is off: it comes before the rest.
        .children((!notes.is_empty()).then(|| div().flex().flex_col().gap_2().children(notes)))
        .children(checks);
    let cancel = button("launch-cancel", tr("ui.common.cancel"), BtnKind::Secondary).on_click(
        cx.listener(|this, _, _, cx| {
            this.launch = None;
            cx.notify();
        }),
    );
    let confirm = button_with_icon(
        "launch-go",
        AppIcon::Play,
        tr("ui.launch.confirm"),
        BtnKind::Primary,
    );
    let confirm = if ready {
        confirm.on_click(cx.listener(|this, _, window, cx| go(this, window, cx)))
    } else {
        disabled(confirm)
    };
    let close = dialog_close("launch-x", true).on_click(cx.listener(|this, _, _, cx| {
        this.launch = None;
        cx.notify();
    }));
    let panel = modal_panel(560.)
        .max_h(relative(0.94))
        .child(dialog_title(title, close).flex_none())
        .child(choices)
        .children(refusal.map(Div::flex_none))
        .child(
            div()
                .flex()
                .flex_none()
                .justify_end()
                .gap_2()
                .child(cancel)
                .child(confirm),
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
