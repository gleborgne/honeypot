//! Parts of the first page: the documents the agents publish, their notes, the linked projects.
//! And one document: the points to handle, or its text.

use gpui_kit::*;
use honeypot_core::{Actor, ItemStatus, TaskId};
use jiff::Timestamp;

use super::home_points::at_work;
use super::open_tab;
use super::page_parts::{COLUMN, PAGE_SIDE, agent_chip, page_choice, page_heading, segment_line};
use crate::app::Shell;
use crate::screens::link_picker;
use crate::screens::pickers::Place;
use honeypot_client::Links;
use honeypot_client::board::{DocumentDetail, DocumentItem, DocumentSummary};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::markdown::markdown;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::Row;
use honeypot_view::tabs::Tab;
use honeypot_view::thread::{self as model, ItemFilter};

/// "Audit, yesterday at 16:05".
fn signature(document: &DocumentSummary) -> String {
    format!(
        "{}, {}",
        model::author_name(&document.updated_by),
        model::stamp(document.updated_at, Timestamp::now())
    )
}

pub(super) fn heading(text: SharedString) -> Div {
    div()
        .text_size(theme::text_lead())
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
}

fn section(title: SharedString) -> Div {
    div().flex().flex_col().gap_3().child(heading(title))
}

// ---------------------------------------------------------------- on the first page

/// The documents the agents published, without the one whose text already shows.
pub(super) fn published(
    shell: &Shell,
    shown: Option<&str>,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let documents = &shell.thread.documents;
    let mut listed = documents
        .iter()
        .filter(|d| Some(d.name.as_str()) != shown)
        .peekable();
    listed.peek()?;
    let mut list = card().overflow_hidden();
    for (ix, document) in listed.enumerate() {
        let line = document_row(document, cx);
        list = list.child(if ix > 0 {
            line.border_t_1().border_color(c(theme::BORDER))
        } else {
            line
        });
    }
    Some(section(tr("ui.thread.documents")).child(list))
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
            .flex_wrap()
            .items_center()
            .gap_x_3()
            .gap_y_1()
            .pt_1p5()
            .children(
                (counts.total <= 30)
                    .then(|| segment_line(&model::item_segments(counts), 18., true)),
            )
            .child(
                div()
                    .text_size(theme::text_secondary())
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
                open_tab(this, Tab::Document(name.clone()), cx);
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
                    .text_size(theme::text_lead())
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
pub(super) fn notes(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    if shell.thread.notes.is_empty() {
        return None;
    }
    let open = shell.thread.page(&Tab::Home).show_notes;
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
                let page = this.thread.page_mut(&Tab::Home);
                page.show_notes = !page.show_notes;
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
                    .child(markdown(
                        SharedString::from(format!("note-{}", note.topic)),
                        note.text.clone(),
                    )),
            );
        }
    }
    Some(column)
}

fn set_links(shell: &mut Shell, links: Links, window: &mut Window, cx: &mut Context<Shell>) {
    if let Some(task) = shell.cockpit.selected.clone() {
        shell.call_to(
            shell.machine_of(&task),
            window,
            cx,
            move |client| client.link_task(&task, links),
            |_, (), _, _| {},
        );
    }
}

/// The groups and projects of the task: remove one, add one. A closed task only names them.
pub(super) fn projects(shell: &Shell, row: &Row, cx: &mut Context<Shell>) -> Div {
    let linked = row.task.links();
    let block = section(tr("ui.thread.projects"));
    if row.task.closed_at.is_some() {
        let projects = linked.projects.iter();
        let mut names = row.task.group_names.clone();
        names.extend(projects.map(|p| shell.store.at(&row.task.id).project_name(p)));
        return block.child(names.join(", "));
    }
    block
        .child(link_picker::chips(
            shell,
            Place::Description,
            &linked,
            set_links,
            cx,
        ))
        .child(muted(tr("ui.thread.projects.hint")))
}

// ---------------------------------------------------------------- one document

pub(super) fn document(
    shell: &Shell,
    row: &Row,
    name: &str,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let tab = Tab::Document(name.to_owned());
    let page = shell.thread.page(&tab);
    let summary = shell
        .thread
        .documents
        .iter()
        .find(|d| d.name == name)
        .cloned();
    let title = summary
        .as_ref()
        .map_or_else(|| name.to_owned(), |d| d.title.clone());
    let detail = page.document.as_ref();
    let counts = summary.as_ref().map(|d| d.counts).unwrap_or_default();
    let points = counts.total > 0;
    let report = page.report || !points;

    let mut head = div()
        .flex()
        .flex_none()
        .flex_col()
        .gap_2()
        .pt_5()
        .px(px(PAGE_SIDE))
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(page_heading(title));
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
                    .child(
                        div()
                            .flex_none()
                            .text_size(theme::text_heading())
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
                    .child(
                        page_choice("doc-points", tr("ui.thread.document.items"), !report)
                            .on_click(shows_report(&tab, false, cx)),
                    )
                    .child(
                        page_choice("doc-report", tr("ui.thread.document.report"), report)
                            .on_click(shows_report(&tab, true, cx)),
                    ),
            );
    } else {
        head = head.pb_4();
    }
    let body = match detail {
        None => muted(tr("ui.project.loading")),
        Some(detail) if report => div().max_w(px(760.)).min_w_0().child(
            markdown(
                SharedString::from(format!("report-{name}")),
                detail.text.clone(),
            )
            .selectable(true)
            .text_size(theme::text_lead()),
        ),
        Some(detail) => items(shell, &tab, &row.task.id, detail, cx),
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
                .track_scroll(&page.scroll)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_none()
                        .max_w(px(COLUMN + 2. * PAGE_SIDE))
                        .px(px(PAGE_SIDE))
                        .pt_4()
                        .pb_8()
                        .child(body),
                ),
        )
        .into_any_element()
}

/// Chooses between the points and the text of the document.
fn shows_report(
    tab: &Tab,
    report: bool,
    cx: &mut Context<Shell>,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let tab = tab.clone();
    cx.listener(move |this: &mut Shell, _: &ClickEvent, _, cx| {
        this.thread.page_mut(&tab).report = report;
        cx.notify();
    })
}

fn items(
    shell: &Shell,
    tab: &Tab,
    task: &TaskId,
    detail: &DocumentDetail,
    cx: &mut Context<Shell>,
) -> Div {
    let chosen = shell.thread.page(tab).filter;
    let mut filters = div().flex().flex_wrap().gap_1p5().pb_3();
    for filter in ItemFilter::ALL {
        let n = detail
            .items
            .iter()
            .filter(|i| filter.keeps(i.status))
            .count();
        let on = filter == chosen;
        let page = tab.clone();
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
                .text_size(theme::text_secondary())
                .cursor_pointer()
                .role(Role::Button)
                .aria_label(label.clone())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.thread.page_mut(&page).filter = filter;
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
        list = list.child(item_row(shell, tab, task, &detail.summary.name, item, cx));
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
    shell.call_to(
        shell.machine_of(&task),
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

pub(super) fn item_sign(status: ItemStatus) -> (AppIcon, theme::Color) {
    match status {
        ItemStatus::Verified => (AppIcon::Verified, theme::SUCCESS),
        ItemStatus::Done => (AppIcon::CircleCheck, theme::SUCCESS),
        ItemStatus::Doing => (AppIcon::Doing, theme::RUNNING),
        ItemStatus::Todo => (AppIcon::CircleTodo, theme::TEXT_SUBTLE),
        ItemStatus::Dropped => (AppIcon::Kept, theme::TEXT_SUBTLE),
    }
}

fn item_row(
    shell: &Shell,
    tab: &Tab,
    task: &TaskId,
    document: &str,
    item: &DocumentItem,
    cx: &mut Context<Shell>,
) -> Div {
    let (name, color) = item_sign(item.status);
    let open = shell.thread.page(tab).open_item.as_ref() == Some(&item.id);
    let note = model::item_note(item);
    let agent = item.agent.as_ref().and_then(|a| match &a.actor {
        Actor::Agent(agent) => Some(agent),
        _ => None,
    });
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
    let (id, tab) = (item.id.clone(), tab.clone());
    let title = div()
        .text_size(theme::text_lead())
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
                let open = &mut this.thread.page_mut(&tab).open_item;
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
            .children((!note.is_empty()).then(|| muted(note).truncate()))
            .children(at_work(shell, item.status, agent)),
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
        block = block.child(markdown(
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
        .text_size(theme::text_secondary())
        .child(tr(if status == ItemStatus::Done {
            "ui.thread.items.to_verify"
        } else {
            status_key(status)
        }));
    let colors =
        |bg: theme::Color, fg: theme::Color, border: theme::Color| (c(bg), c(fg), c(border));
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
