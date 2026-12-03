//! Workstreams on the task screen (§8): the "Chantiers" strip under the title, the detail of
//! one workstream, the parent link of a child task, the "Ajouter un chantier" dialog, the
//! activity entries of the parent (questions settled by its supervisor, progress notes) and
//! the "Corriger" dialog.
//!
//! What a pill says comes from `viewmodel::workstream_pill`; this module only draws.

use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::*;
use honeypot_core::{ProjectId, TaskId};

use crate::app::Shell;
use crate::client::*;
use crate::components::*;
use crate::i18n::{tr, trf};
use crate::theme::{self, c};
use crate::viewmodel::{self, StateFamily, WorkstreamPill};

/// What the workstream parts of the task screen hold.
#[derive(Default)]
pub struct WorkstreamsState {
    /// The pill chosen in the strip: (parent task, workstream task). `None` = the parent's run.
    pub selected: Option<(TaskId, TaskId)>,
    pub add: Option<AddDialog>,
    pub correct: Option<CorrectDialog>,
}

impl WorkstreamsState {
    /// The workstream shown for `parent`, if one is chosen.
    pub fn shown(&self, parent: &TaskId) -> Option<&TaskId> {
        self.selected
            .as_ref()
            .filter(|(p, _)| p == parent)
            .map(|(_, child)| child)
    }
}

/// "Ajouter un chantier": project, title, description, success criteria.
pub struct AddDialog {
    pub parent_project: ProjectId,
    pub parent: TaskId,
    pub project: Option<ProjectId>,
    pub title: Entity<InputState>,
    pub description: Entity<TextareaState>,
    pub criteria: Entity<TextareaState>,
    pub busy: bool,
    pub error: Option<String>,
}

/// "Corriger": a message to a workstream after its supervisor answered one of its questions.
pub struct CorrectDialog {
    pub project: ProjectId,
    pub task: TaskId,
    pub question: String,
    pub answer: String,
    pub text: Entity<InputState>,
}

// ---------------------------------------------------------------- parent link

/// "Fait partie de <tâche mère>" at the top of a child task's screen.
pub fn parent_link(card: &TaskCard, cx: &mut Context<Shell>) -> Option<Stateful<Div>> {
    let parent = card.live_parent()?.clone();
    let task = parent.task.clone();
    let label = viewmodel::join_meta([parent.label(), parent.project_label()]);
    Some(
        div()
            .id("parent-link")
            .flex()
            .flex_none()
            .items_center()
            .gap_1p5()
            .px_5()
            .pt_2()
            .text_size(px(theme::TEXT_META))
            .text_color(c(theme::TEXT_SUBTLE))
            .child(icon_colored(AppIcon::Link, ICON_SMALL, theme::TEXT_SUBTLE))
            .child(tr("ui.workstream.part_of"))
            .child(
                div()
                    .id("parent-link-open")
                    .min_w_0()
                    .truncate()
                    .text_color(c(theme::LINK))
                    .cursor_pointer()
                    .hover(|s| s.text_color(c(theme::LINK_HOVER)).underline())
                    .role(Role::Link)
                    .aria_label(label.clone())
                    .child(label)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_task(&task, window, cx);
                    })),
            ),
    )
}

// ---------------------------------------------------------------- strip

/// The "Chantiers" strip: the parent's own run first, then one pill per workstream.
pub fn strip(shell: &Shell, card: &TaskCard, cx: &mut Context<Shell>) -> Option<Stateful<Div>> {
    let items = card.workstream_list();
    if items.is_empty() {
        return None;
    }
    let shown = shell.workstreams.shown(&card.id).cloned();
    let own = viewmodel::own_pill(card, &shell.store.inbox);
    let mut row = div()
        .id("workstreams-strip")
        .flex()
        .flex_none()
        .flex_wrap()
        .items_center()
        .gap_2()
        .px_5()
        .py_2()
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(section_label_icon(
            AppIcon::Workstreams,
            tr("ui.workstream.title"),
        ))
        .child(pill_view(
            "ws-pill-own".into(),
            &own,
            tr("ui.workstream.own").to_string(),
            shown.is_none(),
            None,
            card.id.clone(),
            cx,
        ));
    for (ix, ws) in items.iter().enumerate() {
        let pill = viewmodel::workstream_pill(ws);
        let selected = shown.as_ref() == Some(&ws.task);
        row = row.child(pill_view(
            SharedString::from(format!("ws-pill-{ix}")),
            &pill,
            pill.project.clone(),
            selected,
            Some(ws.task.clone()),
            card.id.clone(),
            cx,
        ));
    }
    Some(row)
}

/// One pill: state icon, project (or "Tâche mère"), short state. Amber only when it needs the
/// human.
fn pill_view(
    id: SharedString,
    pill: &WorkstreamPill,
    name: String,
    selected: bool,
    child: Option<TaskId>,
    parent: TaskId,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    // Amber says "needs you"; the chosen pill has its own mark: a dark 2 px ring.
    let bg = if pill.your_turn {
        theme::accent_soft()
    } else if selected {
        c(theme::SURFACE_MUTED)
    } else {
        c(theme::SURFACE)
    };
    let border = match (selected, pill.your_turn) {
        (true, _) => c(theme::TEXT),
        (false, true) => c(theme::ACCENT),
        (false, false) => c(theme::BORDER),
    };
    let icon_color = if pill.family == StateFamily::YourTurn {
        theme::TEXT
    } else {
        pill.family.color()
    };
    let view = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap_1p5()
        .h(px(28.))
        .px_2p5()
        .rounded_full()
        .border_1()
        .border_color(border)
        .bg(bg)
        .cursor_pointer()
        .role(Role::Tab)
        .aria_selected(selected)
        .aria_label(SharedString::from(format!("{name} · {}", pill.state)))
        .text_size(px(theme::TEXT_SECONDARY))
        .whitespace_nowrap()
        .child(icon_colored(pill.icon, ICON_SMALL, icon_color))
        .child(
            div()
                .font_weight(if selected {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(c(theme::TEXT))
                .child(name),
        )
        .child(
            div()
                .text_color(c(if pill.your_turn {
                    theme::ACCENT_TEXT_ON_SOFT
                } else {
                    theme::TEXT_SUBTLE
                }))
                .child(pill.state.clone()),
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            this.workstreams.selected = child.clone().map(|c| (parent.clone(), c));
            cx.notify();
        }));
    let view = if selected { view.border_2() } else { view };
    with_tooltip(view, SharedString::from(pill.title.clone()))
}

// ---------------------------------------------------------------- detail

/// The chosen workstream, in place of the parent's work area: its state, last note, pull
/// requests and summary, its open questions, then its steps and agents.
pub fn detail(
    shell: &mut Shell,
    parent: &TaskCard,
    child: &TaskId,
    step_row: impl Fn(&ExecutionView, usize, &StepView, jiff::Timestamp) -> Stateful<Div>,
    agent_row: impl Fn(&viewmodel::AgentRow, usize, &mut Context<Shell>) -> Stateful<Div>,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let Some(ws) = parent
        .workstream_list()
        .iter()
        .find(|w| &w.task == child)
        .cloned()
    else {
        return div().flex_1().into_any_element();
    };
    let pill = viewmodel::workstream_pill(&ws);
    let now = jiff::Timestamp::now();
    let open = ws.task.clone();
    let mut column = div()
        .id("workstream-detail")
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .gap_4()
        .px_5()
        .py_4()
        .overflow_y_scroll();
    // Title, project, state, and the way to its own task.
    column = column.child(
        div()
            .flex()
            .items_start()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .text_size(px(theme::TEXT_BODY))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(ws.title.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_size(px(theme::TEXT_META))
                            .text_color(c(theme::TEXT_SUBTLE))
                            .child(icon_colored(pill.icon, ICON_SMALL, pill.family.color()))
                            .child(viewmodel::join_meta([
                                pill.project.clone(),
                                pill.state.clone(),
                            ])),
                    ),
            )
            .child(
                icon_button(
                    "workstream-open",
                    AppIcon::Link,
                    tr("ui.workstream.open"),
                    IconBtnKind::Ghost,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_task(&open, window, cx);
                })),
            ),
    );
    if !ws.available {
        return column
            .child(muted(tr("ui.workstream.state.gone")))
            .into_any_element();
    }
    // The last progress note of its agents.
    if let Some(note) = &ws.last_progress {
        column = column.child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(section_label(tr("ui.workstream.progress")))
                .child(
                    div()
                        .text_size(px(theme::TEXT_SECONDARY))
                        .child(note.note.clone()),
                )
                .child(
                    div()
                        .text_size(px(theme::TEXT_META))
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(viewmodel::join_meta([
                            trf("ui.workstream.agent", &[("agent", note.agent.clone())])
                                .to_string(),
                            viewmodel::format_age(minutes_since(note.at, now)),
                        ])),
                ),
        );
    }
    // Pull requests and summary.
    if !ws.pull_requests.is_empty() || ws.summary_path.is_some() {
        let mut outputs = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(section_label(tr("ui.workstream.outputs")));
        for url in &ws.pull_requests {
            outputs = outputs.child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .min_w_0()
                    .text_size(px(theme::TEXT_SECONDARY))
                    .child(icon_colored(
                        AppIcon::PullRequest,
                        ICON_SMALL,
                        theme::TEXT_SUBTLE,
                    ))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_family(theme::MONO)
                            .child(url.clone()),
                    ),
            );
        }
        if let Some(summary) = &ws.summary_path {
            outputs = outputs.child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_size(px(theme::TEXT_SECONDARY))
                    .child(icon_colored(
                        AppIcon::Summary,
                        ICON_SMALL,
                        theme::TEXT_SUBTLE,
                    ))
                    .child(trf("ui.workstream.summary", &[("file", summary.clone())])),
            );
        }
        column = column.child(outputs);
    }
    // Its open questions (the human answers them from the decision band).
    if !ws.questions.is_empty() {
        let mut questions = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(section_label(tr("ui.workstream.questions")));
        for q in &ws.questions {
            questions = questions.child(
                div()
                    .flex()
                    .items_start()
                    .gap_1p5()
                    .text_size(px(theme::TEXT_SECONDARY))
                    .child(icon_colored(
                        AppIcon::Question,
                        ICON_SMALL,
                        theme::TEXT_SUBTLE,
                    ))
                    .child(div().flex_1().min_w_0().child(q.question.clone())),
            );
        }
        column = column.child(questions);
    }
    // Its steps and agents.
    let exec = shell.store.client.execution(&ws.task).ok().flatten();
    match exec {
        Some(exec) => {
            let mut steps = div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .w(px(280.))
                .flex_none()
                .child(div().pb_1().child(section_label(tr("ui.cockpit.steps"))));
            for (ix, step) in exec.steps.iter().enumerate() {
                steps = steps.child(step_row(&exec, ix, step, now));
            }
            let rows = viewmodel::agent_rows(&exec, &[], now);
            let mut agents = div().flex().flex_col().flex_1().min_w_0().gap_0p5();
            if !rows.is_empty() {
                agents = agents.child(div().pb_1().child(section_label(tr("ui.cockpit.lanes"))));
                for (ix, row) in rows.iter().enumerate() {
                    agents = agents.child(agent_row(row, ix, cx));
                }
            }
            column = column.child(div().flex().flex_wrap().gap_6().child(steps).child(agents));
        }
        None => {
            let key = if ws.launch_pending {
                "ui.workstream.not_launched"
            } else {
                "ui.workstream.no_run"
            };
            column = column.child(muted(tr(key)));
        }
    }
    column.into_any_element()
}

fn minutes_since(at: jiff::Timestamp, now: jiff::Timestamp) -> u32 {
    let seconds = now.as_second().saturating_sub(at.as_second()).max(0);
    u32::try_from(seconds / 60).unwrap_or(u32::MAX)
}

// ---------------------------------------------------------------- add

/// The "Ajouter un chantier" icon button of the header (not on a workstream itself).
pub fn add_button(card: &TaskCard, cx: &mut Context<Shell>) -> Option<Stateful<Div>> {
    if card.live_parent().is_some() {
        return None;
    }
    let project = card.project.clone();
    let task = card.id.clone();
    Some(
        icon_button(
            "add-workstream",
            AppIcon::AddWorkstream,
            tr("ui.workstream.add.tip"),
            IconBtnKind::Ghost,
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            open_add(this, &project, &task, window, cx);
        })),
    )
}

pub fn open_add(
    shell: &mut Shell,
    project: &ProjectId,
    task: &TaskId,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.workstreams.add = Some(AddDialog {
        parent_project: project.clone(),
        parent: task.clone(),
        project: None,
        title: cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("ui.workstream.add.title_placeholder"))
        }),
        description: cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 8)
                .placeholder(tr("ui.workstream.add.description_placeholder"))
        }),
        criteria: cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 6)
                .placeholder(tr("ui.new_task.criteria_placeholder"))
        }),
        busy: false,
        error: None,
    });
    cx.notify();
}

fn send_add(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(dialog) = shell.workstreams.add.as_mut() else {
        return;
    };
    if dialog.busy {
        return;
    }
    let title = dialog.title.read(cx).value().trim().to_string();
    let Some(project) = dialog.project.clone() else {
        dialog.error = Some(tr("ui.workstream.add.need_project").to_string());
        cx.notify();
        return;
    };
    if title.is_empty() {
        dialog.error = Some(tr("ui.workstream.add.need_title").to_string());
        cx.notify();
        return;
    }
    let request = NewWorkstream {
        project,
        title,
        description: dialog.description.read(cx).value().to_string(),
        criteria: crate::screens::inbox::parse_criteria(&dialog.criteria.read(cx).value()),
    };
    let parent_project = dialog.parent_project.clone();
    let parent = dialog.parent.clone();
    dialog.busy = true;
    dialog.error = None;
    cx.notify();
    shell.call(
        window,
        cx,
        move |client| Ok(client.add_workstream(&parent_project, &parent, request)),
        |shell, result, _, cx| {
            match result {
                Ok(()) => shell.workstreams.add = None,
                // A refusal (409: nested workstream, key used) stays in the dialog.
                Err(error) => {
                    if let Some(dialog) = shell.workstreams.add.as_mut() {
                        dialog.busy = false;
                        dialog.error = Some(error.to_string());
                    }
                }
            }
            cx.notify();
        },
    );
}

/// The dialog, over the shell.
pub fn add_dialog(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let dialog = shell.workstreams.add.as_ref()?;
    let mut projects = div().flex().flex_wrap().gap_2();
    for (ix, project) in shell.store.projects.iter().enumerate() {
        let pick = project.id.clone();
        let name = if project.name.is_empty() {
            project.id.to_string()
        } else {
            project.name.clone()
        };
        projects = projects.child(
            choice(
                ("ws-project", ix),
                name,
                dialog.project.as_ref() == Some(&project.id),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(d) = this.workstreams.add.as_mut() {
                    d.project = Some(pick.clone());
                    d.error = None;
                }
                cx.notify();
            })),
        );
    }
    let close = dialog_close("ws-add-x", !dialog.busy).on_click(cx.listener(|this, _, _, cx| {
        this.workstreams.add = None;
        cx.notify();
    }));
    let go = button_with_icon(
        "ws-add-go",
        AppIcon::AddWorkstream,
        tr("ui.workstream.add.confirm"),
        BtnKind::Primary,
    );
    let go = if dialog.busy {
        disabled(go)
    } else {
        go.on_click(cx.listener(|this, _, window, cx| send_add(this, window, cx)))
    };
    let panel = modal_panel(560.)
        .child(dialog_title(tr("ui.workstream.add.title"), close))
        .child(muted(tr("ui.workstream.add.hint")))
        .child(field(tr("ui.workstream.add.project"), projects))
        .child(field(
            tr("ui.workstream.add.task_title"),
            Input::new(&dialog.title),
        ))
        .child(field(
            tr("ui.new_task.description"),
            Textarea::new(&dialog.description),
        ))
        .child(field(
            tr("ui.new_task.criteria"),
            Textarea::new(&dialog.criteria),
        ))
        .children(dialog.error.clone().map(|error| {
            div()
                .text_size(px(theme::TEXT_SECONDARY))
                .text_color(c(theme::DANGER))
                .child(error)
        }))
        .child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(
                    button("ws-add-cancel", tr("ui.common.cancel"), BtnKind::Secondary).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.workstreams.add = None;
                            cx.notify();
                        }),
                    ),
                )
                .child(go),
        );
    Some(modal("ws-add-scrim", panel))
}

fn field(label: impl Into<SharedString>, content: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(section_label(label))
        .child(content)
}

// ---------------------------------------------------------------- activity

/// The workstream entries of the parent's activity: the questions its supervisor settled
/// (each with "Corriger"), and the last progress note of each workstream.
pub fn activity(shell: &mut Shell, card: &TaskCard, cx: &mut Context<Shell>) -> Option<Div> {
    let items = card.workstream_list().to_vec();
    if items.is_empty() {
        return None;
    }
    let questions = shell
        .store
        .client
        .workstream_questions(&card.project, &card.id)
        .unwrap_or_default();
    let now = jiff::Timestamp::now();
    let mut block = div().flex().flex_col().gap_2().child(
        div()
            .text_size(px(theme::TEXT_BODY))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(c(theme::TEXT))
            .child(tr("ui.workstream.title")),
    );
    let project_of = |task: &TaskId| {
        items
            .iter()
            .find(|w| &w.task == task)
            .map(|w| w.project_label())
            .unwrap_or_default()
    };
    for (ix, q) in viewmodel::settled_questions(&questions)
        .into_iter()
        .enumerate()
    {
        let by = q.answered_by.clone().unwrap_or_default();
        let answer = q.answer.clone().unwrap_or_default();
        let project = q.project.clone();
        let task = q.task.clone();
        let question = q.question.clone();
        let answer_text = answer.clone();
        block = block.child(
            div()
                .flex()
                .items_start()
                .gap_2()
                .child(icon_colored(
                    AppIcon::Correct,
                    ICON_SMALL,
                    theme::TEXT_SUBTLE,
                ))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            div()
                                .text_size(px(theme::TEXT_SECONDARY))
                                .font_weight(FontWeight::MEDIUM)
                                .child(trf("ui.workstream.settled", &[("agent", by)])),
                        )
                        .child(
                            div()
                                .text_size(px(theme::TEXT_META))
                                .text_color(c(theme::TEXT_SUBTLE))
                                .child(viewmodel::join_meta([
                                    project_of(&q.task),
                                    trf("ui.workstream.agent", &[("agent", q.agent.clone())])
                                        .to_string(),
                                    viewmodel::format_age(minutes_since(q.asked_at, now)),
                                ])),
                        )
                        .child(
                            div().text_size(px(theme::TEXT_SECONDARY)).child(trf(
                                "ui.workstream.question",
                                &[("text", question.clone())],
                            )),
                        )
                        .child(
                            div()
                                .text_size(px(theme::TEXT_SECONDARY))
                                .text_color(c(theme::TEXT_STRONG_MUTED))
                                .child(trf("ui.workstream.answer", &[("text", answer)])),
                        ),
                )
                .child(
                    with_tooltip(
                        button_with_icon(
                            SharedString::from(format!("ws-correct-{ix}")),
                            AppIcon::Correct,
                            tr("ui.workstream.correct"),
                            BtnKind::Ghost,
                        ),
                        tr("ui.workstream.correct_tip"),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.workstreams.correct = Some(CorrectDialog {
                            project: project.clone(),
                            task: task.clone(),
                            question: question.clone(),
                            answer: answer_text.clone(),
                            text: cx.new(|cx| {
                                InputState::new(window, cx)
                                    .placeholder(tr("ui.workstream.correct_placeholder"))
                            }),
                        });
                        cx.notify();
                    })),
                ),
        );
    }
    for ws in &items {
        let Some(note) = &ws.last_progress else {
            continue;
        };
        block = block.child(
            div()
                .flex()
                .items_start()
                .gap_2()
                .child(icon_colored(
                    AppIcon::Workstreams,
                    ICON_SMALL,
                    theme::TEXT_SUBTLE,
                ))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            div()
                                .text_size(px(theme::TEXT_SECONDARY))
                                .font_weight(FontWeight::MEDIUM)
                                .child(trf(
                                    "ui.workstream.progress_of",
                                    &[("project", ws.project_label())],
                                )),
                        )
                        .child(
                            div()
                                .text_size(px(theme::TEXT_SECONDARY))
                                .child(note.note.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(theme::TEXT_META))
                                .text_color(c(theme::TEXT_SUBTLE))
                                .child(viewmodel::join_meta([
                                    trf("ui.workstream.agent", &[("agent", note.agent.clone())])
                                        .to_string(),
                                    viewmodel::format_age(minutes_since(note.at, now)),
                                ])),
                        ),
                ),
        );
    }
    Some(block)
}

// ---------------------------------------------------------------- correct

fn send_correct(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(dialog) = shell.workstreams.correct.as_ref() else {
        return;
    };
    let text = dialog.text.read(cx).value().trim().to_string();
    if text.is_empty() {
        return;
    }
    let project = dialog.project.clone();
    let task = dialog.task.clone();
    shell.workstreams.correct = None;
    shell.call(
        window,
        cx,
        move |client| client.workstream_message(&project, &task, &text),
        |shell, _, _, cx| {
            crate::screens::lifecycle::show_toast(
                shell,
                tr("ui.workstream.correct_sent").to_string(),
                cx,
            );
        },
    );
    cx.notify();
}

pub fn correct_dialog(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let dialog = shell.workstreams.correct.as_ref()?;
    let close = dialog_close("ws-correct-x", true).on_click(cx.listener(|this, _, _, cx| {
        this.workstreams.correct = None;
        cx.notify();
    }));
    let panel = modal_panel(520.)
        .child(dialog_title(tr("ui.workstream.correct_title"), close))
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .text_size(px(theme::TEXT_SECONDARY))
                .child(trf(
                    "ui.workstream.question",
                    &[("text", dialog.question.clone())],
                ))
                .child(div().text_color(c(theme::TEXT_STRONG_MUTED)).child(trf(
                    "ui.workstream.answer",
                    &[("text", dialog.answer.clone())],
                ))),
        )
        .child(Input::new(&dialog.text))
        .child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(
                    button(
                        "ws-correct-cancel",
                        tr("ui.common.cancel"),
                        BtnKind::Secondary,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.workstreams.correct = None;
                        cx.notify();
                    })),
                )
                .child(
                    button_with_icon(
                        "ws-correct-go",
                        AppIcon::Send,
                        tr("ui.workstream.correct_send"),
                        BtnKind::Primary,
                    )
                    .on_click(cx.listener(|this, _, window, cx| send_correct(this, window, cx))),
                ),
        );
    Some(modal("ws-correct-scrim", panel))
}
