//! What the task is about: its description, the documents the agents publish, their notes, the
//! linked projects. And one document: the points to handle, or its text.

use gpui_kit::component::text::TextView;
use gpui_kit::*;
use honeypot_core::{Actor, ItemStatus, ProjectId, TaskId};
use jiff::Timestamp;

use super::{
    INDENT, Panel, SIDE, agent_chip, breadcrumb, open_panel, panel_tab, segment_line, task_header,
};
use crate::app::Shell;
use crate::board::Row;
use crate::client::board::{DocumentDetail, DocumentItem, DocumentSummary};
use crate::components::*;
use crate::i18n::{tr, trf, trn};
use crate::screens::{description, lifecycle};
use crate::theme::{self, c};
use crate::thread::{self as model, ItemFilter};

/// "Audit, yesterday at 16:05".
fn signature(document: &DocumentSummary) -> String {
    format!(
        "{}, {}",
        model::author_name(&document.updated_by),
        model::stamp(document.updated_at, Timestamp::now())
    )
}

fn heading(text: SharedString) -> Div {
    div()
        .text_size(px(15.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
}

fn section(title: SharedString) -> Div {
    div().flex().flex_col().gap_3().child(heading(title))
}

// ---------------------------------------------------------------- the description tab

pub fn description(
    shell: &mut Shell,
    row: &Row,
    agents_hidden: bool,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let text = match shell.store.task(&row.task.id).cloned() {
        Some(card) => description::panel(shell, &card, true, window, cx),
        // A closed task: nothing to write any more.
        None => TextView::markdown("closed-description", row.task.description.clone())
            .selectable(true)
            .into_any_element(),
    };
    let mut column = div()
        .flex()
        .flex_col()
        .flex_none()
        .w_full()
        .gap(px(28.))
        .px(px(SIDE))
        .py_6()
        .child(text);
    if !shell.thread.documents.is_empty() {
        let mut list = card().overflow_hidden();
        for (ix, document) in shell.thread.documents.iter().enumerate() {
            let line = document_row(document, cx);
            list = list.child(if ix > 0 {
                line.border_t_1().border_color(c(theme::BORDER))
            } else {
                line
            });
        }
        column = column.child(section(tr("ui.thread.documents")).child(list));
    }
    if !shell.thread.notes.is_empty() {
        column = column.child(notes(shell, cx));
    }
    column = column.child(projects(shell, row, cx));
    div()
        .flex()
        .flex_col()
        .size_full()
        .child(task_header(shell, row, agents_hidden, cx))
        .children(lifecycle::error_line(shell, cx))
        .child(
            div()
                .id("description-page")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&shell.thread.scroll)
                .child(column),
        )
        .into_any_element()
}

fn document_row(document: &DocumentSummary, cx: &mut Context<Shell>) -> Stateful<Div> {
    let name = document.name.clone();
    let counts = &document.counts;
    let progress = (counts.total > 0).then(|| {
        let mut text = model::handled_text(counts);
        if counts.verified > 0 {
            text = format!(
                "{text}, {}",
                trn("ui.thread.items.verified_count", counts.verified)
            );
        }
        div()
            .flex()
            .items_center()
            .gap_3()
            .pt_1p5()
            .children(
                (counts.total <= 30)
                    .then(|| segment_line(&model::item_segments(counts), 18., true)),
            )
            .child(
                div()
                    .text_size(px(theme::TEXT_SECONDARY))
                    .text_color(c(theme::TEXT_STRONG_MUTED))
                    .child(text),
            )
    });
    focusable(
        div()
            .id(SharedString::from(format!("document-{name}")))
            .flex()
            .items_start()
            .gap(px(14.))
            .px(px(18.))
            .py(px(14.))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(document.title.clone())
            .hover(|s| s.bg(c(theme::SURFACE_SOFT)))
            .on_click(cx.listener(move |this, _, _, cx| {
                open_panel(this, Panel::Document(name.clone()), cx);
            })),
    )
    .child(
        div()
            .flex_none()
            .mt(px(2.))
            .child(icon(AppIcon::FileRead, ICON)),
    )
    .child(
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap_0p5()
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(document.title.clone()),
            )
            .children((!document.summary.trim().is_empty()).then(|| {
                div()
                    .text_color(c(theme::TEXT_STRONG_MUTED))
                    .child(document.summary.trim().to_owned())
            }))
            .child(muted(signature(document)))
            .children(progress),
    )
    .child(
        div()
            .flex_none()
            .mt(px(2.))
            .child(icon(AppIcon::ChevronRight, ICON)),
    )
}

/// What the agents wrote for each other: folded, it is not meant for the human.
fn notes(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let open = shell.thread.show_notes;
    let title = trn("ui.thread.notes", shell.thread.notes.len());
    let head = focusable(
        div()
            .id("notes-fold")
            .flex()
            .items_center()
            .gap_2()
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(title.clone())
            .aria_expanded(open)
            .on_click(cx.listener(|this, _, _, cx| {
                this.thread.show_notes = !this.thread.show_notes;
                cx.notify();
            })),
    )
    .child(icon(
        if open {
            AppIcon::ChevronDown
        } else {
            AppIcon::ChevronRight
        },
        ICON_SMALL,
    ))
    .child(title);
    let mut column = div()
        .flex()
        .flex_col()
        .gap_3()
        .child(div().flex().child(head));
    if open {
        for note in &shell.thread.notes {
            column = column.child(
                card()
                    .gap_1()
                    .px_4()
                    .py_3()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(note.topic.clone()),
                    )
                    .child(TextView::markdown(
                        SharedString::from(format!("note-{}", note.topic)),
                        note.text.clone(),
                    )),
            );
        }
    }
    column
}

fn link(
    shell: &mut Shell,
    task: TaskId,
    projects: Vec<ProjectId>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.thread.adding_project = false;
    shell.call(
        window,
        cx,
        move |client| client.link_projects(&task, projects),
        |_, (), _, _| {},
    );
}

/// The projects of the task: remove one, add one.
pub fn projects(shell: &Shell, row: &Row, cx: &mut Context<Shell>) -> Div {
    let task = row.task.id.clone();
    let linked = &row.task.projects;
    let closed = row.task.closed_at.is_some();
    let mut chips = div().flex().flex_wrap().items_center().gap_2();
    for project in linked {
        let rest: Vec<ProjectId> = linked.iter().filter(|p| *p != project).cloned().collect();
        let task = task.clone();
        chips = chips.child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .h(px(34.))
                .pl(px(10.))
                .pr_1()
                .rounded(theme::radius_small())
                .border_1()
                .border_color(c(theme::BORDER))
                .font_family(theme::MONO)
                .text_size(px(theme::TEXT_SECONDARY))
                .child(shell.store.project_name(project))
                .children((!closed).then(|| {
                    icon_button(
                        SharedString::from(format!("unlink-{project}")),
                        AppIcon::Close,
                        tr("ui.thread.projects.remove"),
                        IconBtnKind::Ghost,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        link(this, task.clone(), rest.clone(), window, cx);
                    }))
                })),
        );
    }
    let others: Vec<ProjectId> = shell
        .store
        .projects
        .iter()
        .map(|p| p.id.clone())
        .filter(|p| !linked.contains(p))
        .collect();
    if !closed && !others.is_empty() {
        chips = chips.child(
            square_button(
                "link-project",
                AppIcon::Plus,
                vec![tr("ui.thread.projects.add")],
                SquareKind::Outline,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.thread.adding_project = !this.thread.adding_project;
                cx.notify();
            })),
        );
    }
    let mut block = section(tr("ui.thread.projects")).child(chips);
    if shell.thread.adding_project {
        let mut list = div().flex().flex_wrap().gap_2();
        for project in others {
            let mut all = linked.clone();
            all.push(project.clone());
            let task = task.clone();
            list = list.child(
                choice(
                    SharedString::from(format!("link-{project}")),
                    shell.store.project_name(&project),
                    false,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    link(this, task.clone(), all.clone(), window, cx);
                })),
            );
        }
        block = block.child(list);
    }
    block.child(muted(tr("ui.thread.projects.hint")))
}

// ---------------------------------------------------------------- one document

pub fn document(shell: &mut Shell, row: &Row, name: &str, cx: &mut Context<Shell>) -> AnyElement {
    let back = match &shell.thread.from {
        Panel::Description => Panel::Description,
        _ => Panel::Talk,
    };
    let summary = shell
        .thread
        .documents
        .iter()
        .find(|d| d.name == name)
        .cloned();
    let title = summary
        .as_ref()
        .map_or_else(|| name.to_owned(), |d| d.title.clone());
    let detail = shell
        .thread
        .document
        .clone()
        .filter(|d| d.summary.name == name);
    let counts = summary.as_ref().map(|d| d.counts).unwrap_or_default();
    let points = counts.total > 0;
    let report = shell.thread.report || !points;

    let mut head = div()
        .flex()
        .flex_none()
        .flex_col()
        .gap_2()
        .pt(px(14.))
        .pl_6()
        .pr(px(SIDE))
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(breadcrumb(row, back, title, cx));
    if let Some(summary) = &summary {
        let by = match &summary.updated_by.actor {
            Actor::Agent(agent) => {
                Some(agent_chip("document-author", shell, agent, cx).into_any_element())
            }
            _ => None,
        };
        head = head.child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .pl(px(INDENT - 24.))
                .children(by)
                .child(muted(trf(
                    "ui.thread.document.published",
                    &[("time", model::stamp(summary.updated_at, Timestamp::now()))],
                ))),
        );
    }
    if points {
        head = head
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .pt_1()
                    .pl(px(INDENT - 24.))
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(model::handled_text(&counts)),
                    )
                    .children(
                        (counts.total <= 14)
                            .then(|| segment_line(&model::item_segments(&counts), 26., true)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(c(theme::TEXT_STRONG_MUTED))
                            .child(model::verified_text(&counts)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap_3()
                    .mb(px(-1.))
                    .pl(px(INDENT - 24.))
                    .child(
                        panel_tab("doc-points", tr("ui.thread.document.items"), !report).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.thread.report = false;
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        panel_tab("doc-report", tr("ui.thread.document.report"), report).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.thread.report = true;
                                cx.notify();
                            }),
                        ),
                    ),
            );
    } else {
        head = head.pb_4();
    }
    let body = match &detail {
        None => muted(tr("ui.project.loading")),
        Some(detail) if report => div().max_w(px(760.)).min_w_0().child(
            TextView::markdown(
                SharedString::from(format!("report-{name}")),
                detail.text.clone(),
            )
            .selectable(true)
            .text_size(px(15.)),
        ),
        Some(detail) => items(shell, &row.task.id, detail, cx),
    };
    div()
        .flex()
        .flex_col()
        .size_full()
        .child(head)
        .child(
            div()
                .id("document-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&shell.thread.scroll)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_none()
                        .pl(px(INDENT))
                        .pr(px(SIDE))
                        .pt_4()
                        .pb_8()
                        .child(body),
                ),
        )
        .into_any_element()
}

fn items(shell: &Shell, task: &TaskId, detail: &DocumentDetail, cx: &mut Context<Shell>) -> Div {
    let chosen = shell.thread.filter;
    let mut filters = div().flex().flex_wrap().gap_1p5().pb_3();
    for filter in ItemFilter::ALL {
        let n = detail
            .items
            .iter()
            .filter(|i| filter.keeps(i.status))
            .count();
        let on = filter == chosen;
        let label = format!("{}, {n}", tr(filter.label_key()));
        let pill = focusable(
            div()
                .id(filter.label_key())
                .flex()
                .items_center()
                .h(px(36.))
                .px(px(14.))
                .rounded_full()
                .border_1()
                .text_size(px(theme::TEXT_SECONDARY))
                .cursor_pointer()
                .role(Role::Button)
                .aria_label(label.clone())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.thread.filter = filter;
                    cx.notify();
                })),
        )
        .child(label);
        filters = filters.child(if on {
            pill.bg(c(theme::TEXT))
                .border_color(c(theme::TEXT))
                .text_color(c(theme::SURFACE))
        } else {
            pill.border_color(c(theme::BORDER_STRONG))
                .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
        });
    }
    let mut list = div().flex().flex_col().child(filters);
    let mut shown = 0;
    for item in detail.items.iter().filter(|i| chosen.keeps(i.status)) {
        shown += 1;
        list = list.child(item_row(shell, task, &detail.summary.name, item, cx));
    }
    if shown == 0 {
        list = list.child(muted(tr("ui.thread.items.none")));
    }
    list
}

fn set_status(
    shell: &mut Shell,
    task: TaskId,
    document: String,
    item: String,
    status: ItemStatus,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    // Dropping needs a reason; the human's own choice is one.
    let note = (status == ItemStatus::Dropped).then(|| tr("ui.thread.items.dropped_by_you").into());
    shell.call(
        window,
        cx,
        move |client| client.set_item(&task, &document, &item, status, note),
        |_, (), _, _| {},
    );
}

/// Makes a button give `status` to a point.
fn sets(
    button: Stateful<Div>,
    task: &TaskId,
    document: &str,
    item: &DocumentItem,
    status: ItemStatus,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let (task, document, item) = (task.clone(), document.to_owned(), item.id.clone());
    button.on_click(cx.listener(move |this, _, window, cx| {
        cx.stop_propagation();
        set_status(
            this,
            task.clone(),
            document.clone(),
            item.clone(),
            status,
            window,
            cx,
        );
    }))
}

fn item_row(
    shell: &Shell,
    task: &TaskId,
    document: &str,
    item: &DocumentItem,
    cx: &mut Context<Shell>,
) -> Div {
    let (name, color) = match item.status {
        ItemStatus::Verified => (AppIcon::Verified, theme::SUCCESS),
        ItemStatus::Done => (AppIcon::CircleCheck, theme::SUCCESS),
        ItemStatus::Doing => (AppIcon::Doing, theme::RUNNING),
        ItemStatus::Todo => (AppIcon::CircleTodo, theme::TEXT_SUBTLE),
        ItemStatus::Dropped => (AppIcon::Kept, theme::TEXT_SUBTLE),
    };
    let open = shell.thread.open_item.as_ref() == Some(&item.id);
    let note = model::item_note(item);
    let check: AnyElement = if item.status == ItemStatus::Done {
        let button = square_button(
            SharedString::from(format!("verify-{}", item.id)),
            AppIcon::Check,
            vec![tr("ui.thread.items.verify")],
            SquareKind::Primary,
        );
        sets(button, task, document, item, ItemStatus::Verified, cx).into_any_element()
    } else {
        div().flex_none().size(px(TALL)).into_any_element()
    };
    let id = item.id.clone();
    let title = div()
        .text_size(px(15.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(item.title.clone());
    let title = if item.status == ItemStatus::Dropped {
        title.text_color(c(theme::TEXT_SUBTLE))
    } else {
        title
    };
    let head = focusable(
        div()
            .id(SharedString::from(format!("item-{}", item.id)))
            .flex()
            .items_center()
            .gap_3()
            .min_h(px(60.))
            .py_2()
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(item.title.clone())
            .aria_expanded(open)
            .on_click(cx.listener(move |this, _, _, cx| {
                let open = &mut this.thread.open_item;
                *open = (open.as_ref() != Some(&id)).then(|| id.clone());
                cx.notify();
            })),
    )
    .child(div().flex_none().child(icon_colored(name, 22., color)))
    .child(
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .child(title)
            .children((!note.is_empty()).then(|| muted(note).truncate())),
    )
    .child(status_pill(item.status))
    .child(check);
    let mut view = div()
        .flex()
        .flex_col()
        .border_t_1()
        .border_color(c(theme::BORDER))
        .child(head);
    if open {
        view = view.child(item_details(task, document, item, cx));
    }
    view
}

/// What the document says about the point, what happened to it, and the human's decisions.
fn item_details(
    task: &TaskId,
    document: &str,
    item: &DocumentItem,
    cx: &mut Context<Shell>,
) -> Div {
    let now = Timestamp::now();
    let mut block = div().flex().flex_col().gap_3().pl(px(34.)).pb_4();
    if let Some(section) = item.section.as_ref().filter(|s| !s.trim().is_empty()) {
        block = block.child(TextView::markdown(
            SharedString::from(format!("item-text-{}", item.id)),
            section.clone(),
        ));
    }
    for log in &item.log {
        let what = match (log.status, log.text.as_ref()) {
            (Some(status), Some(text)) => format!("{} · {text}", tr(status_key(status))),
            (Some(status), None) => tr(status_key(status)).to_string(),
            (None, Some(text)) => text.clone(),
            (None, None) => continue,
        };
        block = block.child(muted(trf(
            "ui.thread.items.log",
            &[
                ("who", model::author_name(&log.by).to_string()),
                ("time", model::stamp(log.at, now)),
                ("what", what),
            ],
        )));
    }
    let mut buttons = div().flex().gap_2();
    if item.status != ItemStatus::Todo {
        let redo = button(
            SharedString::from(format!("redo-{}", item.id)),
            tr("ui.thread.items.redo"),
            BtnKind::Secondary,
        );
        buttons = buttons.child(sets(redo, task, document, item, ItemStatus::Todo, cx));
    }
    if item.status != ItemStatus::Dropped {
        let drop = button(
            SharedString::from(format!("drop-{}", item.id)),
            tr("ui.thread.items.drop"),
            BtnKind::Secondary,
        );
        buttons = buttons.child(sets(drop, task, document, item, ItemStatus::Dropped, cx));
    }
    block.child(buttons)
}

fn status_key(status: ItemStatus) -> &'static str {
    match status {
        ItemStatus::Todo => "ui.thread.item.todo",
        ItemStatus::Doing => "ui.thread.item.doing",
        ItemStatus::Done => "ui.thread.item.done",
        ItemStatus::Verified => "ui.thread.item.verified",
        ItemStatus::Dropped => "ui.thread.item.dropped",
    }
}

fn status_pill(status: ItemStatus) -> Div {
    let pill = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .w(px(92.))
        .h(px(26.))
        .rounded_full()
        .border_1()
        .text_size(px(theme::TEXT_SECONDARY))
        .child(tr(if status == ItemStatus::Done {
            "ui.thread.items.to_verify"
        } else {
            status_key(status)
        }));
    let colors = |bg: u32, fg: u32, border: u32| (c(bg), c(fg), c(border));
    let (bg, fg, border) = match status {
        ItemStatus::Verified => colors(theme::SUCCESS_BG, theme::SUCCESS_TEXT, theme::SUCCESS_BG),
        ItemStatus::Done => colors(theme::SURFACE, theme::SUCCESS_TEXT, theme::SUCCESS),
        ItemStatus::Doing => colors(theme::RUNNING_BG, theme::RUNNING_TEXT, theme::RUNNING_BG),
        ItemStatus::Todo | ItemStatus::Dropped => colors(
            theme::SURFACE_MUTED,
            theme::TEXT_STRONG_MUTED,
            theme::SURFACE_MUTED,
        ),
    };
    pill.bg(bg).text_color(fg).border_color(border)
}
