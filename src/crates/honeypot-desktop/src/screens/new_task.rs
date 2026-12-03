//! New task (NouvelleTache.dc.html): what to do, and how to launch it.

use std::sync::Arc;

use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::*;
use honeypot_core::{ProjectId, TaskId};

use crate::app::{Route, Shell};
use crate::client::*;
use crate::components::*;
use crate::description as model;
use crate::i18n::{tr, trf, trn};
use crate::screens::description;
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
    /// The orchestrations to choose from, with their steps (preview).
    orchestrations: Vec<OrchestrationSummary>,
    /// Filters the "depends on" list.
    dep_search: Entity<InputState>,
    notice: Option<String>,
    /// The task being edited: the form saves it instead of creating a new one.
    editing: Option<TaskId>,
    /// Images pasted in the description, uploaded once the task exists. Their links are
    /// already in the text.
    pub pending: Vec<PendingImage>,
}

/// An image pasted before the task exists.
pub struct PendingImage {
    /// `capture-<n>.<ext>`, the name its link uses.
    pub name: String,
    pub image: description::Incoming,
    /// Drawn in the form (clipboard bytes only).
    pub preview: Option<Arc<Image>>,
}

impl NewTaskState {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let dep_search =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr("ui.new_task.depends_search")));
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
            dep_search,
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
            pending: Vec::new(),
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
            self.orchestrations = store.client.orchestrations().unwrap_or_default();
        }
        if self.options.orchestration.is_empty() {
            self.options.orchestration = self
                .orchestrations
                .first()
                .map(|o| o.id.clone())
                .unwrap_or_default();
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

fn clear(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.new_task.pending.clear();
    let st = &shell.new_task;
    for input in [&st.title, &st.ticket, &st.when_at] {
        input.update(cx, |i, cx| i.set_value("", window, cx));
    }
    for area in [&st.description, &st.criteria] {
        area.update(cx, |i, cx| i.set_value("", window, cx));
    }
}

/// Pasted images in the description: their links go in at the cursor, the images wait for
/// the task to exist.
fn paste_images(
    shell: &mut Shell,
    images: Vec<description::Incoming>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let st = &mut shell.new_task;
    for image in images {
        let Some(ext) = image.extension() else {
            st.notice = Some(
                trf(
                    "ui.description.upload_failed",
                    &[
                        ("file", String::from("?")),
                        ("reason", tr("ui.description.error.type").to_string()),
                    ],
                )
                .to_string(),
            );
            continue;
        };
        let text = st.description.read(cx).value().to_string();
        let referenced = model::referenced_files(&text);
        let name = model::next_capture_name(
            st.pending
                .iter()
                .map(|p| p.name.as_str())
                .chain(referenced.iter().map(String::as_str)),
            ext,
        );
        let cursor = st.description.read(cx).cursor();
        let insert = model::line_insertion(&text, cursor, &model::image_link(&name));
        st.description
            .update(cx, |e, cx| e.insert(insert, window, cx));
        st.pending.push(PendingImage {
            name,
            preview: image.preview_image(),
            image,
        });
    }
    cx.notify();
}

/// Demo: a title, a line of text and a pasted screenshot.
pub fn demo_paste(shell: &mut Shell, png: Vec<u8>, window: &mut Window, cx: &mut Context<Shell>) {
    // Demo data, like the mock's tasks (not UI text).
    let st = &shell.new_task;
    st.title.update(cx, |i, cx| {
        i.set_value("Menu mobile : le panneau déborde", window, cx)
    });
    st.description.update(cx, |i, cx| {
        let text = "Sur un écran de 360 px, le panneau du menu sort de l'écran :\n";
        i.set_value(text, window, cx);
        i.set_selected_range(text.len()..text.len(), cx);
    });
    paste_images(
        shell,
        vec![description::Incoming::Bytes {
            media_type: "image/png".into(),
            bytes: png,
        }],
        window,
        cx,
    );
}

/// Removes a pasted image and its link.
fn remove_pending(shell: &mut Shell, name: &str, window: &mut Window, cx: &mut Context<Shell>) {
    let st = &mut shell.new_task;
    st.pending.retain(|p| p.name != name);
    let text = st.description.read(cx).value().to_string();
    let changed = model::remove_link_lines(&text, name);
    if changed != text {
        st.description
            .update(cx, |e, cx| e.replace_all(changed, window, cx));
    }
    cx.notify();
}

/// Uploads the images pasted before the task existed. A failed one loses its link (the task
/// keeps the rest) and the banner names it; the task itself is never undone.
fn upload_pending(
    shell: &mut Shell,
    project: ProjectId,
    task: TaskId,
    text: String,
    // Set when the launch waits for the images (see `submit`): started once they are up.
    start: Option<LaunchOptions>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let pending = std::mem::take(&mut shell.new_task.pending);
    // Only the images the text still shows.
    let pending: Vec<PendingImage> = pending
        .into_iter()
        .filter(|p| model::is_referenced(&text, &p.name))
        .collect();
    if pending.is_empty() {
        return;
    }
    for image in &pending {
        if let Some(preview) = &image.preview {
            description::remember(shell, &task, &image.name, Arc::clone(preview));
        }
    }
    let jobs: Vec<(String, description::Incoming)> =
        pending.into_iter().map(|p| (p.name, p.image)).collect();
    description::spawn(
        shell,
        window,
        cx,
        {
            let task = task.clone();
            move |client| {
                let mut fixed = text.clone();
                let mut failed = Vec::new();
                for (name, image) in jobs {
                    match description::upload(client, &project, &task, &name, image) {
                        Ok(stored) if stored == name => {}
                        Ok(stored) => fixed = model::rename_link(&fixed, &name, &stored),
                        Err(_) => {
                            fixed = model::remove_link_lines(&fixed, &name);
                            failed.push(name);
                        }
                    }
                }
                if fixed != text {
                    // Best effort: a link left behind shows an empty image, nothing worse.
                    let _ = client.set_task_description(&project, &task, &fixed);
                }
                let started = start.map(|options| client.start_execution(&task, options));
                (failed, started)
            }
        },
        move |shell, (failed, started), _, cx| {
            if let Some(Err(e)) = started {
                shell.store.error = Some(e.to_string());
            }
            if !failed.is_empty() {
                shell.store.error = Some(
                    trf("ui.new_task.images_failed", &[("files", failed.join(", "))]).to_string(),
                );
            }
            cx.notify();
        },
    );
}

/// The images waiting for the task, under the description.
fn pending_strip(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    let st = &shell.new_task;
    if st.pending.is_empty() {
        return None;
    }
    let mut tiles = div().flex().flex_wrap().gap_2();
    for image in &st.pending {
        let name = image.name.clone();
        let picture = div()
            .flex()
            .items_center()
            .justify_center()
            .size(px(56.))
            .overflow_hidden()
            .rounded(theme::radius_small())
            .border_1()
            .border_color(c(theme::BORDER))
            .bg(c(theme::SURFACE_MUTED))
            .child(match &image.preview {
                Some(preview) => img(Arc::clone(preview))
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .into_any_element(),
                None => icon_colored(AppIcon::Image, ICON, theme::TEXT_SUBTLE).into_any_element(),
            });
        tiles = tiles.child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .pr_1()
                .rounded(theme::radius_small())
                .border_1()
                .border_color(c(theme::BORDER))
                .child(picture)
                .child(
                    div()
                        .text_size(px(theme::TEXT_META))
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(image.name.clone()),
                )
                .child(
                    icon_button(
                        SharedString::from(format!("nt-remove-{}", image.name)),
                        AppIcon::Close,
                        trf("ui.new_task.remove_image", &[("file", image.name.clone())]),
                        IconBtnKind::Danger,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        remove_pending(this, &name, window, cx)
                    })),
                ),
        );
    }
    Some(
        div()
            .flex()
            .flex_col()
            .gap_1p5()
            .child(muted(trf(
                "ui.new_task.images_pending",
                &[("count", st.pending.len().to_string())],
            )))
            .child(tiles),
    )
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
    let text = edit.description.clone();
    let project = st.project.clone();
    shell.call(
        window,
        cx,
        move |client| client.update_task(&task, edit),
        move |shell, (), window, cx| {
            if let Some(project) = project {
                upload_pending(shell, project, id.clone(), text, None, window, cx);
            }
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
    // Agents read the images next to `task.md` when a step launches: with pasted images,
    // "now" means create, upload, then start, so the first step sees them.
    let description = st.description.read(cx).value().to_string();
    let start_after_upload = (launch == LaunchWhen::Now
        && st
            .pending
            .iter()
            .any(|p| model::is_referenced(&description, &p.name)))
    .then(|| LaunchOptions {
        repos: st
            .repos
            .iter()
            .filter(|(_, on)| *on)
            .map(|(r, _)| r.clone())
            .collect(),
        ..st.options.clone()
    });
    let launch = if start_after_upload.is_some() {
        LaunchWhen::Todo
    } else {
        launch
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
    // Pasted images go up once the task exists.
    let (project, text) = (request.project.clone(), request.description.clone());
    shell.call(
        window,
        cx,
        move |client| client.create_task(request),
        move |shell, id, window, cx| {
            let opens_task = start_after_upload.is_some();
            upload_pending(
                shell,
                project,
                id.clone(),
                text,
                start_after_upload,
                window,
                cx,
            );
            clear(shell, window, cx);
            match launch {
                LaunchWhen::Todo if !opens_task => shell.go(Route::Kanban, window, cx),
                _ => shell.open_task(&id, window, cx),
            }
        },
    );
}

/// At most this many tasks in the "depends on" list: the search narrows it.
const DEPENDS_SHOWN: usize = 6;

fn kind_icon(kind: StepKind) -> AppIcon {
    match kind {
        StepKind::Agent => AppIcon::Agent,
        StepKind::Supervised => AppIcon::Supervised,
        StepKind::HumanGate => AppIcon::HumanGate,
        StepKind::Action => AppIcon::Action,
        StepKind::Loop => AppIcon::Loop,
    }
}

/// The steps of the chosen orchestration, read before launching (wide windows).
fn steps_preview(summary: Option<&OrchestrationSummary>) -> Div {
    let mut panel = card()
        .p_4()
        .gap_3()
        .child(section_label(tr("ui.new_task.preview")));
    let Some(summary) = summary else {
        return panel.child(muted(tr("ui.new_task.preview_none")));
    };
    panel = panel.child(
        div()
            .font_weight(FontWeight::SEMIBOLD)
            .child(summary.id.clone()),
    );
    if !summary.description.is_empty() {
        panel = panel.child(muted(summary.description.clone()));
    }
    let mut steps = div().flex().flex_col().gap_2();
    for (ix, step) in summary.steps.iter().enumerate() {
        let mut text = div().flex().flex_col().flex_1().min_w_0().child(
            div()
                .text_size(px(theme::TEXT_SECONDARY))
                .font_weight(FontWeight::MEDIUM)
                .child(format!("{}. {}", ix + 1, step.id)),
        );
        let kind = tr(viewmodel::step_kind_key(step.kind)).to_string();
        let detail = if step.detail.is_empty() {
            kind
        } else {
            format!("{kind} · {}", step.detail)
        };
        text = text.child(
            div()
                .text_size(px(theme::TEXT_META))
                .text_color(c(theme::TEXT_SUBTLE))
                .child(detail),
        );
        steps = steps.child(
            div()
                .flex()
                .items_start()
                .gap_2()
                .child(div().pt(px(2.)).child(icon_colored(
                    kind_icon(step.kind),
                    ICON,
                    theme::TEXT_SUBTLE,
                )))
                .child(text),
        );
    }
    if summary.steps.is_empty() {
        steps = steps.child(muted(tr("ui.new_task.preview_no_steps")));
    }
    panel.child(steps)
}

/// "Depends on": the chosen task, a search field and the first matching tasks of the project
/// that are not done yet.
fn depends_field(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let st = &shell.new_task;
    let editing = st.editing.clone();
    let mut field = div().flex().flex_col().gap_2();
    if let Some(dep) = &st.depends_on {
        let title = shell
            .store
            .task(dep)
            .map(|t| t.title.clone())
            .unwrap_or_else(|| dep.to_string());
        field = field.child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(choice("nt-dep-chosen", title, true))
                .child(
                    icon_button(
                        "nt-dep-clear",
                        AppIcon::Close,
                        tr("ui.new_task.depends_clear"),
                        IconBtnKind::Ghost,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.new_task.depends_on = None;
                        cx.notify();
                    })),
                ),
        );
    }
    let query = st.dep_search.read(cx).value().trim().to_lowercase();
    let candidates: Vec<&TaskCard> = shell
        .store
        .tasks
        .iter()
        .filter(|t| {
            Some(&t.project) == st.project.as_ref()
                && Some(&t.id) != editing.as_ref()
                && Some(&t.id) != st.depends_on.as_ref()
                && t.status != Some(honeypot_core::ExecutionStatus::Succeeded)
                && (query.is_empty() || t.title.to_lowercase().contains(&query))
        })
        .collect();
    field = field.child(Input::new(&st.dep_search).prefix(icon_colored(
        AppIcon::Search,
        ICON,
        theme::TEXT_SUBTLE,
    )));
    let mut list = div().flex().flex_col();
    for task in candidates.iter().take(DEPENDS_SHOWN) {
        let id = task.id.clone();
        list = list.child(
            div()
                .id(format!("nt-dep-{id}"))
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .rounded(theme::radius_small())
                .cursor_pointer()
                .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
                .child(status_dot(viewmodel::task_dot(task)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(theme::TEXT_SECONDARY))
                        .child(task.title.clone()),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.new_task.depends_on = Some(id.clone());
                    let search = this.new_task.dep_search.clone();
                    search.update(cx, |i, cx| i.set_value("", window, cx));
                    cx.notify();
                })),
        );
    }
    if candidates.is_empty() {
        list = list.child(muted(tr("ui.new_task.depends_empty")));
    } else if candidates.len() > DEPENDS_SHOWN {
        list = list.child(muted(trn(
            "ui.new_task.depends_more",
            candidates.len() - DEPENDS_SHOWN,
        )));
    }
    field.child(list)
}

pub fn render(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let st = &shell.new_task;
    let editing = st.editing.clone();
    let wide = crate::layout::viewport_width(window) >= 1600.;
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
        // The human name on the button; the id (folder under `projects/`) in its tooltip.
        let tip = trf("ui.new_task.project_id", &[("id", id.to_string())]);
        projects = projects.child(with_tooltip(
            choice(
                format!("nt-project-{id}"),
                project.label(),
                st.project.as_ref() == Some(&id),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.new_task.project = Some(id.clone());
                this.new_task.depends_on = None;
                let store = &this.store;
                this.new_task.sync_repos(store);
                cx.notify();
            })),
            tip,
        ));
    }

    let depends = depends_field(shell, cx);
    let st = &shell.new_task;

    let when_choice =
        |id: &'static str, key: &'static str, value: When, cx: &mut Context<Shell>| {
            choice(id, tr(key), st.when == value).on_click(cx.listener(move |this, _, _, cx| {
                this.new_task.when = value;
                cx.notify();
            }))
        };
    let mut when = div()
        .flex()
        .flex_wrap()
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
    for summary in &st.orchestrations {
        let pick = summary.id.clone();
        orchestrations = orchestrations.child(
            choice(
                format!("nt-orch-{}", summary.id),
                summary.id.clone(),
                st.options.orchestration == summary.id,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.new_task.options.orchestration = pick.clone();
                cx.notify();
            })),
        );
    }
    let chosen = st
        .orchestrations
        .iter()
        .find(|o| o.id == st.options.orchestration);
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
        .flex_wrap()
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
        .flex_1()
        .min_w_0()
        .max_w(px(760.))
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
    let weak = cx.weak_entity();
    let description_area = Textarea::new(&st.description).on_paste(move |item, window, app| {
        let images = description::incoming_images(item);
        if images.is_empty() {
            return false;
        }
        // After the paste action: the text area is still busy with it.
        let weak = weak.clone();
        window.defer(app, move |window, app| {
            let _ = weak.update(app, |shell, cx| paste_images(shell, images, window, cx));
        });
        true
    });
    let description_field = div()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(description_area)
        .child(muted(tr("ui.new_task.description_hint")))
        .children(pending_strip(shell, cx));
    let st = &shell.new_task;
    form = form
        .child(field(
            tr("ui.new_task.description"),
            description_field.into_any_element(),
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
        let mut orch_field = div().flex().flex_col().gap_1p5().child(orchestrations);
        // Narrow windows have no preview column: the steps fit on one line.
        if !wide && let Some(summary) = chosen.filter(|s| !s.steps.is_empty()) {
            let names: Vec<&str> = summary.steps.iter().map(|s| s.id.as_str()).collect();
            orch_field = orch_field.child(muted(names.join(" → ")));
        }
        form = form.child(
            card()
                .p_4()
                .gap_3()
                .child(section_label(tr("ui.new_task.launch_options")))
                .child(field(tr("ui.new_task.when"), when.into_any_element()))
                .child(field(
                    tr("ui.launch.orchestration"),
                    orch_field.into_any_element(),
                ))
                .child(field(tr("ui.launch.mode"), modes.into_any_element()))
                .child(field(tr("ui.launch.repos"), repos.into_any_element())),
        );
    }
    let mut content = div()
        .flex()
        .items_start()
        .justify_center()
        .gap_6()
        .w_full()
        .p_6()
        .child(form);
    if wide && editing.is_none() {
        content = content.child(
            div()
                .flex_none()
                .w(px(380.))
                .pt(px(52.))
                .child(steps_preview(chosen)),
        );
    }

    // The icon of the main button follows what it does: save, launch, schedule or add.
    let (create_icon, create_label) = match st.when {
        _ if editing.is_some() => (AppIcon::Check, tr("ui.common.save")),
        When::Now => (AppIcon::Play, tr("ui.new_task.create_and_launch")),
        When::At => (AppIcon::Schedule, tr("ui.new_task.create_and_schedule")),
        When::Todo => (AppIcon::Plus, tr("ui.new_task.create")),
    };
    // Pinned under the form, so the main action never scrolls away.
    let footer = div()
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .px_6()
        .py_3()
        .border_t_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(theme::TEXT_SECONDARY))
                .text_color(c(theme::DANGER))
                .children(st.notice.clone()),
        )
        .child(
            button("nt-cancel", tr("ui.common.cancel"), BtnKind::Secondary).on_click(cx.listener(
                |this, _, window, cx| match this.new_task.editing.take() {
                    Some(task) => this.open_task(&task, window, cx),
                    None => this.go(Route::Kanban, window, cx),
                },
            )),
        )
        .child(
            button_with_icon("nt-create", create_icon, create_label, BtnKind::Primary)
                .on_click(cx.listener(|this, _, window, cx| submit(this, window, cx))),
        );
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(
            div()
                .id("new-task")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(content),
        )
        .child(footer)
        .into_any_element()
}
