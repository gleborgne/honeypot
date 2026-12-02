//! New task (NouvelleTache.dc.html): what to do, and how to launch it.

use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::*;
use honeypot_core::{ProjectId, TaskId};

use crate::app::{Route, Shell};
use crate::client::*;
use crate::components::*;
use crate::i18n::tr;
use crate::store::Store;
use crate::theme::{self, c};
use crate::viewmodel;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum When {
    Now,
    At,
    Todo,
}

pub struct NewTaskState {
    title: Entity<InputState>,
    ticket: Entity<InputState>,
    when_at: Entity<InputState>,
    description: Entity<TextareaState>,
    criteria: Entity<TextareaState>,
    project: Option<ProjectId>,
    depends_on: Option<TaskId>,
    when: When,
    options: LaunchOptions,
    repos: Vec<(String, bool)>,
    orchestrations: Vec<String>,
    notice: Option<String>,
    /// The task being edited: the form saves it instead of creating a new one.
    editing: Option<TaskId>,
}

impl NewTaskState {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        Self {
            title: cx.new(|cx| {
                InputState::new(window, cx).placeholder(tr("ui.new_task.title_placeholder"))
            }),
            ticket: cx.new(|cx| {
                InputState::new(window, cx).placeholder(tr("ui.new_task.ticket_placeholder"))
            }),
            when_at: cx.new(|cx| {
                InputState::new(window, cx).placeholder(tr("ui.new_task.when_placeholder"))
            }),
            description: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(4, 10)
                    .placeholder(tr("ui.new_task.description_placeholder"))
            }),
            criteria: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(3, 8)
                    .placeholder(tr("ui.new_task.criteria_placeholder"))
            }),
            project: None,
            depends_on: None,
            when: When::Now,
            options: LaunchOptions::default(),
            repos: vec![],
            orchestrations: vec![],
            notice: None,
            editing: None,
        }
    }

    /// Opens the form on an existing task. Called after the screen opened; the fields come
    /// from the service (`fields`).
    pub fn edit(
        &mut self,
        task: TaskId,
        fields: &TaskFields,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        self.editing = Some(task);
        self.notice = None;
        self.project = Some(fields.project.clone());
        self.depends_on = fields.depends_on.clone();
        self.title
            .update(cx, |i, cx| i.set_value(fields.title.clone(), window, cx));
        self.description.update(cx, |i, cx| {
            i.set_value(fields.description.clone(), window, cx)
        });
        self.criteria.update(cx, |i, cx| {
            i.set_value(fields.criteria.join("\n"), window, cx)
        });
    }

    /// Called when the screen opens: default project and the lists the form needs.
    pub fn prepare(&mut self, project: Option<ProjectId>, store: &Store) {
        self.notice = None;
        self.editing = None;
        if self.project.is_none() || project.is_some() {
            self.project = project.or_else(|| store.projects.first().map(|p| p.id.clone()));
        }
        self.orchestrations.clear();
        self.repos.clear();
        self.fill(store);
    }

    /// Fills the form with a task drafted from a chat (§9 "Créer une tâche"). The human reads,
    /// corrects and saves it: nothing is created here. Called after the screen opened.
    pub fn prefill(
        &mut self,
        project: ProjectId,
        draft: &viewmodel::TaskDraft,
        store: &Store,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        self.editing = None;
        self.project = Some(project);
        self.depends_on = None;
        self.sync_repos(store);
        self.title
            .update(cx, |i, cx| i.set_value(draft.title.clone(), window, cx));
        self.description.update(cx, |i, cx| {
            i.set_value(draft.description.clone(), window, cx)
        });
        self.criteria
            .update(cx, |i, cx| i.set_value("", window, cx));
    }

    /// Fills what is still missing once the service answered (the lists load in the background);
    /// the user's choices stay.
    pub fn fill(&mut self, store: &Store) {
        if self.project.is_none() {
            self.project = store.projects.first().map(|p| p.id.clone());
        }
        if self.orchestrations.is_empty() {
            self.orchestrations = store
                .client
                .orchestrations()
                .map(|l| l.into_iter().map(|o| o.id).collect())
                .unwrap_or_default();
        }
        if self.options.orchestration.is_empty() {
            self.options.orchestration = self.orchestrations.first().cloned().unwrap_or_default();
        }
        if self.repos.is_empty() {
            self.sync_repos(store);
        }
    }

    fn sync_repos(&mut self, store: &Store) {
        self.repos = store
            .projects
            .iter()
            .find(|p| Some(&p.id) == self.project.as_ref())
            .map(|p| p.repos.iter().map(|r| (r.clone(), true)).collect())
            .unwrap_or_default();
    }
}

fn lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Opens the edit form on a task (the "Modifier" button of the task detail).
pub fn open_edit(shell: &mut Shell, task: &TaskId, window: &mut Window, cx: &mut Context<Shell>) {
    shell.go(Route::NewTask, window, cx);
    let id = task.clone();
    let wanted = task.clone();
    shell.call(
        window,
        cx,
        move |client| client.task_fields(&wanted),
        move |shell, fields, window, cx| {
            shell.new_task.edit(id, &fields, window, cx);
            cx.notify();
        },
    );
}

fn clear(shell: &Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let st = &shell.new_task;
    for input in [&st.title, &st.ticket, &st.when_at] {
        input.update(cx, |i, cx| i.set_value("", window, cx));
    }
    for area in [&st.description, &st.criteria] {
        area.update(cx, |i, cx| i.set_value("", window, cx));
    }
}

fn save_edit(shell: &mut Shell, task: TaskId, window: &mut Window, cx: &mut Context<Shell>) {
    let st = &shell.new_task;
    let title = st.title.read(cx).value().trim().to_string();
    if title.is_empty() {
        shell.new_task.notice = Some(tr("ui.new_task.title_required").to_string());
        cx.notify();
        return;
    }
    let edit = TaskEdit {
        title,
        description: st.description.read(cx).value().to_string(),
        criteria: lines(&st.criteria.read(cx).value()),
        depends_on: st.depends_on.clone(),
    };
    let id = task.clone();
    shell.call(
        window,
        cx,
        move |client| client.update_task(&task, edit),
        move |shell, (), window, cx| {
            clear(shell, window, cx);
            shell.new_task.editing = None;
            shell.open_task(&id, window, cx);
        },
    );
}

fn submit(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if let Some(task) = shell.new_task.editing.clone() {
        return save_edit(shell, task, window, cx);
    }
    let st = &shell.new_task;
    let title = st.title.read(cx).value().trim().to_string();
    let Some(project) = st.project.clone() else {
        return;
    };
    if title.is_empty() {
        shell.new_task.notice = Some(tr("ui.new_task.title_required").to_string());
        cx.notify();
        return;
    }
    let ticket = st.ticket.read(cx).value().trim().to_string();
    let launch = match st.when {
        When::Now => LaunchWhen::Now,
        When::Todo => LaunchWhen::Todo,
        When::At => LaunchWhen::At(st.when_at.read(cx).value().trim().to_string()),
    };
    let request = NewTaskRequest {
        project,
        title,
        ticket: (!ticket.is_empty()).then_some(ticket),
        description: st.description.read(cx).value().to_string(),
        criteria: lines(&st.criteria.read(cx).value()),
        attachments: vec![],
        depends_on: st.depends_on.clone(),
        launch: launch.clone(),
        options: LaunchOptions {
            repos: st
                .repos
                .iter()
                .filter(|(_, on)| *on)
                .map(|(r, _)| r.clone())
                .collect(),
            ..st.options.clone()
        },
    };
    // The form is cleared only once the service accepted the task (it stays filled on error).
    shell.call(
        window,
        cx,
        move |client| client.create_task(request),
        move |shell, id, window, cx| {
            clear(shell, window, cx);
            match launch {
                LaunchWhen::Todo => shell.go(Route::Kanban, window, cx),
                _ => shell.open_task(&id, window, cx),
            }
        },
    );
}

pub fn render(shell: &mut Shell, _window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let st = &shell.new_task;
    let editing = st.editing.clone();
    let field = |label: SharedString, content: AnyElement| {
        div()
            .flex()
            .flex_col()
            .gap_1p5()
            .child(section_label(label))
            .child(content)
    };

    let mut projects = div().flex().flex_wrap().gap_2();
    for project in &shell.store.projects {
        let id = project.id.clone();
        projects = projects.child(
            choice(
                format!("nt-project-{id}"),
                id.to_string(),
                st.project.as_ref() == Some(&id),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.new_task.project = Some(id.clone());
                this.new_task.depends_on = None;
                let store = &this.store;
                this.new_task.sync_repos(store);
                cx.notify();
            })),
        );
    }

    // "Depends on": tasks of the project that are not done yet.
    let mut depends = div().flex().flex_wrap().gap_2().child(
        choice(
            "nt-dep-none",
            tr("ui.new_task.depends_none"),
            st.depends_on.is_none(),
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.new_task.depends_on = None;
            cx.notify();
        })),
    );
    for task in shell.store.tasks.iter().filter(|t| {
        Some(&t.project) == st.project.as_ref()
            && Some(&t.id) != editing.as_ref()
            && t.status != Some(honeypot_core::ExecutionStatus::Succeeded)
    }) {
        let id = task.id.clone();
        depends = depends.child(
            choice(
                format!("nt-dep-{id}"),
                task.title.clone(),
                st.depends_on.as_ref() == Some(&id),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.new_task.depends_on = Some(id.clone());
                cx.notify();
            })),
        );
    }

    let when_choice =
        |id: &'static str, key: &'static str, value: When, cx: &mut Context<Shell>| {
            choice(id, tr(key), st.when == value).on_click(cx.listener(move |this, _, _, cx| {
                this.new_task.when = value;
                cx.notify();
            }))
        };
    let mut when = div()
        .flex()
        .items_center()
        .gap_2()
        .child(when_choice("nt-now", "ui.new_task.when_now", When::Now, cx))
        .child(when_choice("nt-at", "ui.new_task.when_at", When::At, cx))
        .child(when_choice(
            "nt-todo",
            "ui.new_task.when_todo",
            When::Todo,
            cx,
        ));
    if st.when == When::At {
        when = when.child(div().w(px(200.)).child(Input::new(&st.when_at)));
    }

    let mut orchestrations = div().flex().flex_wrap().gap_2();
    for name in &st.orchestrations {
        let pick = name.clone();
        orchestrations = orchestrations.child(
            choice(
                format!("nt-orch-{name}"),
                name.clone(),
                st.options.orchestration == *name,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.new_task.options.orchestration = pick.clone();
                cx.notify();
            })),
        );
    }
    let mode_choice =
        |id: &'static str, key: &'static str, value: WorkMode, cx: &mut Context<Shell>| {
            choice(id, tr(key), st.options.mode == value).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.new_task.options.mode = value;
                    cx.notify();
                },
            ))
        };
    let modes = div()
        .flex()
        .gap_2()
        .child(mode_choice(
            "nt-worktree",
            "ui.mode.worktree",
            WorkMode::Worktree,
            cx,
        ))
        .child(mode_choice(
            "nt-branch",
            "ui.mode.current_branch",
            WorkMode::CurrentBranch,
            cx,
        ));
    let mut repos = div().flex().flex_wrap().gap_2();
    for (ix, (name, on)) in st.repos.iter().enumerate() {
        repos = repos.child(
            choice(("nt-repo", ix), name.clone(), *on).on_click(cx.listener(
                move |this, _, _, cx| {
                    let flag = &mut this.new_task.repos[ix].1;
                    *flag = !*flag;
                    cx.notify();
                },
            )),
        );
    }

    let mut form = div()
        .flex()
        .flex_col()
        .gap_4()
        .w_full()
        .max_w(px(760.))
        .p_6()
        .child(page_title(if editing.is_some() {
            tr("ui.new_task.edit_title")
        } else {
            tr("ui.new_task.title")
        }));
    // The project and the ticket are fixed once the task exists.
    if editing.is_none() {
        form = form.child(field(
            tr("ui.new_task.project"),
            projects.into_any_element(),
        ));
    }
    form = form.child(field(
        tr("ui.new_task.name"),
        Input::new(&st.title).into_any_element(),
    ));
    if editing.is_none() {
        form = form.child(field(
            tr("ui.new_task.ticket"),
            Input::new(&st.ticket).into_any_element(),
        ));
    }
    form = form
        .child(field(
            tr("ui.new_task.description"),
            Textarea::new(&st.description).into_any_element(),
        ))
        .child(field(
            tr("ui.new_task.criteria"),
            Textarea::new(&st.criteria).into_any_element(),
        ))
        .child(field(
            tr("ui.new_task.depends_on"),
            depends.into_any_element(),
        ));
    if editing.is_none() {
        form = form.child(
            card()
                .p_4()
                .gap_3()
                .child(section_label(tr("ui.new_task.launch_options")))
                .child(field(tr("ui.new_task.when"), when.into_any_element()))
                .child(field(
                    tr("ui.launch.orchestration"),
                    orchestrations.into_any_element(),
                ))
                .child(field(tr("ui.launch.mode"), modes.into_any_element()))
                .child(field(tr("ui.launch.repos"), repos.into_any_element())),
        );
    }
    if let Some(notice) = st.notice.clone() {
        form = form.child(div().text_color(c(theme::DANGER)).child(notice));
    }
    // The icon of the main button follows what it does: save, launch, schedule or add.
    let (create_icon, create_label) = match st.when {
        _ if editing.is_some() => (AppIcon::Check, tr("ui.common.save")),
        When::Now => (AppIcon::Play, tr("ui.new_task.create_and_launch")),
        When::At => (AppIcon::Schedule, tr("ui.new_task.create_and_schedule")),
        When::Todo => (AppIcon::Plus, tr("ui.new_task.create")),
    };
    form = form.child(
        div()
            .flex()
            .justify_end()
            .gap_2()
            .child(
                button("nt-cancel", tr("ui.common.cancel"), BtnKind::Secondary).on_click(
                    cx.listener(|this, _, window, cx| match this.new_task.editing.take() {
                        Some(task) => this.open_task(&task, window, cx),
                        None => this.go(Route::Kanban, window, cx),
                    }),
                ),
            )
            .child(
                button_with_icon("nt-create", create_icon, create_label, BtnKind::Primary)
                    .on_click(cx.listener(|this, _, window, cx| submit(this, window, cx))),
            ),
    );
    div()
        .id("new-task")
        .size_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .child(form.flex_none())
        .into_any_element()
}
