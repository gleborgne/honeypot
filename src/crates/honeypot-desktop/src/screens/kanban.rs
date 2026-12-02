//! Kanban (Kanban.dc.html). Columns are COMPUTED from the execution status: dragging cannot move a
//! card anywhere. The only drags are sorting "To do" and dropping a "To do" card onto
//! "In progress", which opens the launch dialog.

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::*;
use honeypot_core::{KanbanColumn, TaskId};

use crate::app::Shell;
use crate::client::*;
use crate::components::*;
use crate::i18n::{tr, trn};
use crate::screens::launch::LaunchDialog;
use crate::theme::{self, c};
use crate::viewmodel::{self, DropAction};

/// What a card carries while it is dragged.
#[derive(Clone)]
struct DragCard {
    id: TaskId,
    title: String,
}

/// The ghost under the cursor.
struct DragGhost {
    title: String,
}

impl Render for DragGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(238.))
            .p_3()
            .rounded(theme::radius_menu())
            .border_1()
            .border_color(c(theme::TEXT))
            .bg(c(theme::SURFACE))
            .text_color(c(theme::TEXT))
            .opacity(0.9)
            .font_weight(FontWeight::SEMIBOLD)
            .child(self.title.clone())
    }
}

pub struct KanbanState {
    search: Entity<InputState>,
    /// Short message under the title (refused drop).
    notice: Option<String>,
}

impl KanbanState {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr("ui.kanban.search")));
        cx.subscribe_in(
            &search,
            window,
            |_: &mut Shell, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            },
        )
        .detach();
        Self {
            search,
            notice: None,
        }
    }
}

fn drop_on_column(
    shell: &mut Shell,
    drag: &DragCard,
    column: KanbanColumn,
    before: Option<TaskId>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(card) = shell.store.task(&drag.id).cloned() else {
        return;
    };
    shell.kanban.notice = None;
    match viewmodel::drop_action(&card, column, &shell.store.tasks) {
        DropAction::Reorder => {
            // Priorities are per project: only the cards of the project count.
            let order: Vec<TaskId> = shell
                .store
                .tasks
                .iter()
                .filter(|t| {
                    t.project == card.project && viewmodel::column_of(t) == KanbanColumn::Todo
                })
                .map(|t| t.id.clone())
                .collect();
            let before = before.filter(|b| order.contains(b));
            let new_order = viewmodel::reorder(&order, &card.id, before.as_ref());
            let project = card.project.clone();
            shell.call(
                window,
                cx,
                move |client| client.reorder_todo(&project, new_order),
                |_, _, _, _| {},
            );
        }
        DropAction::OpenLaunch => {
            shell.launch = Some(LaunchDialog::for_task(&card.id, &shell.store));
            cx.notify();
        }
        DropAction::Refuse => {
            shell.kanban.notice = Some(tr("ui.kanban.drop_refused").to_string());
            cx.notify();
        }
    }
}

pub fn render(shell: &mut Shell, _window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let query = shell.kanban.search.read(cx).value().to_string();
    let project = shell.project.as_ref().map(|p| p.as_str().to_owned());
    let columns = viewmodel::kanban_columns(&shell.store.tasks, project.as_deref(), &query);
    let total: usize = columns.iter().map(|col| col.cards.len()).sum();
    let all_tasks = shell.store.tasks.clone();

    let mut board = div().h_full().flex().gap(px(14.)).items_start();
    for column in columns {
        let target = column.column;
        let mut cards = div()
            .id(format!("cards-{target:?}"))
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_2()
            .overflow_y_scroll();
        for card in &column.cards {
            cards = cards.child(card_view(card, &all_tasks, cx));
        }
        board = board.child(
            div()
                .id(format!("column-{target:?}"))
                .flex_none()
                .w(px(262.))
                .h_full()
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .rounded(theme::radius_section())
                .bg(c(theme::COLUMN))
                .drag_over::<DragCard>(|style, _, _, _| style.bg(c(theme::KANBAN_DROP_BG)))
                .on_drop(cx.listener(move |this, drag: &DragCard, window, cx| {
                    drop_on_column(this, drag, target, None, window, cx)
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(px(theme::TEXT_SECONDARY))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(
                            div()
                                .size(px(8.))
                                .rounded_full()
                                .bg(c(viewmodel::column_color(target))),
                        )
                        .child(tr(viewmodel::column_title_key(target)))
                        .child(div().flex_1())
                        .child(
                            div()
                                .font_weight(FontWeight::NORMAL)
                                .text_color(c(theme::TEXT_SUBTLE))
                                .child(column.cards.len().to_string()),
                        ),
                )
                .child(cards),
        );
    }

    let mut subtitle = div()
        .flex()
        .items_baseline()
        .gap_4()
        .child(page_title(tr("ui.kanban.title")))
        .child(muted(trn("ui.kanban.count", total)));
    if let Some(notice) = shell.kanban.notice.clone() {
        subtitle = subtitle.child(
            div()
                .text_size(px(theme::TEXT_SECONDARY))
                .text_color(c(theme::DANGER))
                .child(notice),
        );
    }
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_center()
                .gap_4()
                .px_6()
                .pt_5()
                .pb_3()
                .child(subtitle)
                .child(div().flex_1())
                .child(div().w(px(260.)).child(
                    Input::new(&shell.kanban.search).prefix(icon_colored(
                        AppIcon::Search,
                        ICON,
                        theme::TEXT_SUBTLE,
                    )),
                )),
        )
        .child(
            div()
                .id("board")
                .flex_1()
                .min_h_0()
                .overflow_x_scroll()
                .px_6()
                .pb_6()
                .child(board),
        )
        .into_any_element()
}

fn card_view(card: &TaskCard, all: &[TaskCard], cx: &mut Context<Shell>) -> impl IntoElement {
    let column = viewmodel::column_of(card);
    let blocked = viewmodel::is_blocked(card, all);
    let id = card.id.clone();
    let mut tags = div().flex().flex_wrap().gap_1p5();
    for badge in &card.badges {
        let (text, kind) = viewmodel::badge_view(badge);
        tags = tags.child(tag(text, kind));
    }
    let mut meta = format!("{} · {}", card.project, card.orchestration);
    if let Some(ticket) = &card.ticket {
        meta = format!("{meta} · {ticket}");
    }
    let mut view = div()
        .id(format!("card-{}", card.id))
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded(theme::radius_menu())
        .border_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE))
        .cursor_pointer()
        .hover(|s| s.border_color(c(theme::BORDER_STRONG)))
        .on_click(cx.listener(move |this, _, window, cx| this.open_task(&id, window, cx)))
        .child(
            div()
                .text_size(px(theme::TEXT_META))
                .text_color(c(theme::TEXT_SUBTLE))
                .child(meta),
        )
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(card.title.clone()),
        )
        .child(segment_bar(&viewmodel::segments(card)))
        .child(tags)
        .children(
            crate::screens::lifecycle::kanban_relaunch(card, cx)
                .map(|b| div().flex().justify_end().child(b)),
        );
    if blocked {
        view = view.opacity(0.7);
    }
    if column == KanbanColumn::Todo {
        // Only "To do" cards can be dragged: to be sorted, or to be launched.
        let drag = DragCard {
            id: card.id.clone(),
            title: card.title.clone(),
        };
        let before = card.id.clone();
        view = view
            .on_drag(drag, |d: &DragCard, _offset, _window, cx| {
                let title = d.title.clone();
                cx.new(|_| DragGhost { title })
            })
            .on_drop(cx.listener(move |this, drag: &DragCard, window, cx| {
                cx.stop_propagation();
                drop_on_column(
                    this,
                    drag,
                    KanbanColumn::Todo,
                    Some(before.clone()),
                    window,
                    cx,
                );
            }));
    }
    view
}
