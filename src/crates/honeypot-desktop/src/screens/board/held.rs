//! The tasks that wait for another one (docs/UX-SPEC.md, B4): how many, the links to them, and the
//! order of "Your turn" that puts the ones that hold the most first.

use gpui_kit::*;
use honeypot_core::TaskId;

use crate::app::Shell;
use crate::prefs;
use honeypot_client::board::BoardTask;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::Row;
use honeypot_view::dependents::{Sort, held_by};

/// "2 tasks wait for the end of this one", on the card of a task that waits for the human. One
/// task opens at once; several unfold their list under the line.
pub(super) fn line(shell: &Shell, task: &TaskId, cx: &mut Context<Shell>) -> Option<Div> {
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
    let mark = match (&alone, open) {
        (Some(_), _) => AppIcon::OpenTask,
        (None, true) => AppIcon::ChevronDown,
        (None, false) => AppIcon::ChevronRight,
    };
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
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(label.clone())
            .hover(|s| s.text_color(c(theme::TEXT))),
    )
    .child(icon(AppIcon::Workflow, ICON_SMALL))
    .child(label)
    .child(icon(mark, ICON_SMALL))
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
    Some(
        div()
            .flex()
            .flex_col()
            .gap_1()
            .min_w_0()
            .child(div().flex().child(with_tooltip_lines(button, tip)))
            .children((several && open).then(|| links("card", &held, cx))),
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
pub(super) fn sort_choice(shell: &Shell, rows: &[Row], cx: &mut Context<Shell>) -> Option<Div> {
    let now = prefs::your_turn_sort();
    let holds = |row: &Row| !held_by(&row.task.id, &shell.store.board).is_empty();
    if rows.len() < 2 || (now == Sort::Oldest && !rows.iter().any(holds)) {
        return None;
    }
    let mut choices = div()
        .flex()
        .flex_none()
        .items_center()
        .gap_1p5()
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
