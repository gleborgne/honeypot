//! The tasks that wait for another one (docs/UX-SPEC.md, B4): how many, the links to them, and the
//! order of "Your turn" that puts the ones that hold the most first.

use gpui_kit::*;
use honeypot_core::TaskId;

use super::Drawn;
use crate::app::Shell;
use crate::prefs;
use honeypot_client::board::BoardTask;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::Row;
use honeypot_view::board_layout::shows_order;
use honeypot_view::dependents::{Sort, held_by};

/// "2 tasks wait for the end of this one", on the card of a task that waits for the human. One
/// task opens at once; several unfold their list under the line.
/// `on_honey`: over the strong yellow of the first card.
pub(super) fn line(
    shell: &Shell,
    task: &TaskId,
    on_honey: bool,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let (quiet, strong) = match on_honey {
        true => (theme::ON_ACCENT_MUTED, theme::ON_ACCENT),
        false => (theme::TEXT_SUBTLE, theme::TEXT),
    };
    let held = held_by(task, &shell.store.board);
    let first = held.first()?;
    let alone = (held.len() == 1).then(|| first.id.clone());
    let open = shell.board.held_open.contains(task);
    let label = trn("ui.board.held", held.len());
    let mut tip = match &alone {
        Some(_) => vec![first.title.clone().into()],
        None => vec![tr("ui.board.held.show")],
    };
    tip.push(tr("ui.board.held.tip"));
    let mark = alone.is_none().then_some(match open {
        true => AppIcon::ChevronDown,
        false => AppIcon::ChevronRight,
    });
    let id = task.clone();
    let several = alone.is_none();
    let button = focusable(
        div()
            .id(format!("held-{task}"))
            .flex()
            .flex_none()
            .items_center()
            .gap_1p5()
            .rounded(theme::radius_tiny())
            .text_size(theme::text_secondary())
            .text_color(c(quiet))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(label.clone())
            .hover(move |s| s.text_color(c(strong))),
    )
    .child(icon(AppIcon::Workflow, ICON_SMALL))
    .child(label)
    .children(mark.map(|mark| icon(mark, ICON_SMALL)))
    .on_click(cx.listener(move |this, _, window, cx| {
        cx.stop_propagation();
        if let Some(only) = &alone {
            this.open_task(only, window, cx);
            return;
        }
        if !this.board.held_open.remove(&id) {
            this.board.held_open.insert(id.clone());
        }
        cx.notify();
    }));
    let button = if several {
        button.aria_expanded(open)
    } else {
        button
    };
    let ground = if on_honey {
        theme::HONEY
    } else {
        theme::SURFACE
    };
    Some(
        div()
            .flex()
            .flex_col()
            .gap_1()
            .min_w_0()
            .child(div().flex().child(with_tooltip_lines(button, tip)))
            .child(shell.veils.unfolding(
                SharedString::from(format!("held-unfolds-{task}")),
                ground,
                (several && open).then(|| {
                    let links = links("card", &held, cx);
                    if on_honey {
                        links.p_1().rounded(theme::radius()).bg(c(theme::SURFACE))
                    } else {
                        links
                    }
                }),
            )),
    )
}

/// One link per task. `place` tells apart two lists of the same tasks on one screen.
pub fn links(place: &str, held: &[&BoardTask], cx: &mut Context<Shell>) -> Div {
    let mut list = div().flex().flex_col().min_w_0();
    for task in held {
        let id = task.id.clone();
        list = list.child(
            focusable(
                div()
                    .id(format!("held-{place}-{id}"))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .min_w_0()
                    .min_h(px(28.))
                    .px_1()
                    .rounded(theme::radius_tiny())
                    .text_size(theme::text_secondary())
                    .text_color(c(theme::LINK))
                    .cursor_pointer()
                    .role(Role::Link)
                    .aria_label(task.title.clone())
                    .hover(|s| s.bg(c(theme::SURFACE_SOFT))),
            )
            .child(div().flex_none().child(icon(AppIcon::OpenTask, ICON_SMALL)))
            .child(div().min_w_0().truncate().child(task.title.clone()))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.open_task(&id, window, cx);
            })),
        );
    }
    list
}

/// The choice of the order. Nothing to choose while no task holds another.
pub(super) fn sort_choice(drawn: &Drawn, rows: &[Row], cx: &mut Context<Shell>) -> Option<Div> {
    let now = prefs::your_turn_sort();
    let holds = |row: &Row| !held_by(&row.task.id, &drawn.shell.store.board).is_empty();
    if rows.len() < 2 || (now == Sort::Oldest && !rows.iter().any(holds)) {
        return None;
    }
    if !shows_order(drawn.page) {
        return Some(div().child(sort_icon(now, cx)));
    }
    let mut choices = div()
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .mr_1()
        .child(muted(tr("ui.board.sort")));
    for (sort, id, label, tip) in [
        (
            Sort::Oldest,
            "sort-oldest",
            "ui.board.sort.oldest",
            "ui.board.sort.oldest_tip",
        ),
        (
            Sort::Unblocks,
            "sort-unblocks",
            "ui.board.sort.unblocks",
            "ui.board.sort.unblocks_tip",
        ),
    ] {
        choices = choices.child(
            with_tooltip(choice(id, tr(label), sort == now), tr(tip)).on_click(cx.listener(
                move |_, _, _, cx| {
                    prefs::set_your_turn_sort(sort);
                    cx.notify();
                },
            )),
        );
    }
    Some(choices)
}

/// The same with no room for the words: one icon that says the order now, and takes the other.
fn sort_icon(now: Sort, cx: &mut Context<Shell>) -> Stateful<Div> {
    let (label, other) = match now {
        Sort::Oldest => ("ui.board.sort.oldest", Sort::Unblocks),
        Sort::Unblocks => ("ui.board.sort.unblocks", Sort::Oldest),
    };
    let order = format!("{} {}", tr("ui.board.sort"), tr(label));
    let lines = vec![tr("ui.board.order"), order.into()];
    square_button("board-order", AppIcon::Order, lines, SquareKind::Ghost).on_click(cx.listener(
        move |_, _, _, cx| {
            prefs::set_your_turn_sort(other);
            cx.notify();
        },
    ))
}
