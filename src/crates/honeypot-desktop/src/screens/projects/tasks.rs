//! The tasks under a project: one line each, their status written once on the first of them.

use gpui_kit::*;

use super::fold;
use super::lines::{indented, marked};
use crate::app::Shell;
use crate::screens::board::{counts, group_color};
use crate::screens::launch::LaunchDialog;
use crate::screens::prepare;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::layout::viewport_width;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Group, Tone};
use honeypot_view::project_tree::{Node, TaskLine};

const TASK: f32 = 40.;
/// Where the status is written.
pub(super) const STATUS: f32 = 130.;
/// Below this width the agents and the worktrees of a task are left to its page.
const ROOMY: f32 = 1200.;

/// `None` for the finished ones: they have their own line above, which says so.
fn status_key(group: Group) -> Option<&'static str> {
    Some(match group {
        Group::YourTurn => "ui.tree.column.your_turn",
        Group::Moving => "ui.tree.column.moving",
        Group::Waiting => "ui.tree.column.waiting",
        Group::Later => "ui.tree.column.later",
        Group::Snoozed => "ui.tree.column.snoozed",
        Group::Finished | Group::Closed => return None,
    })
}

pub(super) fn row(
    depth: usize,
    line: TaskLine,
    query: &str,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Div {
    let row = line.row;
    let task = &row.task;
    let id = task.id.clone();
    let mine = row.group == Group::YourTurn;
    let later = row.group == Group::Later;
    let key = status_key(row.group);
    let done = key.is_none();
    let roomy = viewport_width(window) >= ROOMY;

    let status = key.filter(|_| line.first).map(|key| {
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(status_dot(Some(group_color(row.group))))
            .child(muted(tr(key)))
    });
    let title = div()
        .flex_none()
        .max_w(relative(0.48))
        .truncate()
        .font_weight(FontWeight::SEMIBOLD)
        .child(marked(&task.title, query));
    let sentence = div()
        .flex_1()
        .min_w_0()
        .truncate()
        .text_color(c(match row.tone {
            Tone::Plain => theme::TEXT_STRONG_MUTED,
            Tone::Alert => theme::DANGER,
        }))
        .child(row.sentence.clone());
    let also = line.also.first().map(|first| {
        let more = line.also.len() - 1;
        let name = match more {
            0 => first.clone(),
            n => format!("{first} +{n}"),
        };
        with_tooltip(
            div()
                .id(SharedString::from(format!(
                    "also-{}-{id}",
                    line.owner.key()
                )))
                .flex()
                .flex_none()
                .max_w(px(220.))
                .gap_1()
                .text_size(theme::text_meta())
                .text_color(c(theme::TEXT_SUBTLE))
                .child(div().flex_none().child(tr("ui.tree.also")))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(name),
                ),
            line.also.join(", ").into(),
        )
    });
    let progress = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(10.))
        .w(px(170.))
        .children((row.done > 0. && !done).then(|| {
            progress_bar(row.done, theme::TEXT_STRONG_MUTED)
                .w(px(60.))
                .flex_none()
        }))
        .child(muted(row.progress.clone()).min_w_0().truncate());
    let numbers = (roomy && !later).then(|| {
        let works = task.agents + task.worktrees > 0;
        div()
            .flex()
            .flex_none()
            .w(px(78.))
            .children(works.then(|| counts(task)))
    });
    let end = div()
        .flex()
        .flex_none()
        .justify_end()
        .w(px(if later { 84. + 78. + 14. } else { 84. }))
        .child(if later {
            launch(&line.owner, row, cx).into_any_element()
        } else {
            muted(row.when.clone())
                .whitespace_nowrap()
                .into_any_element()
        });

    // A closed task is only read.
    let open = task.closed_at.is_none();
    let edit = open.then(|| edit_button(&line.owner, row, cx));
    let edit = div().flex_none().size(px(34.)).children(edit);

    let band = focusable(
        div()
            .id(SharedString::from(format!(
                "tree-task-{}-{id}",
                line.owner.key()
            )))
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(14.))
            .min_h(px(TASK))
            .pl(px(14.))
            .pr_2()
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(task.title.clone())
            .on_click(cx.listener(move |this, _, window, cx| this.open_task(&id, window, cx))),
    );
    let band = if mine {
        let band = band.bg(c(theme::YOUR_TURN_BG));
        let band = if line.first {
            band.rounded_t(theme::radius_small())
        } else {
            band
        };
        if line.last {
            band.rounded_b(theme::radius_small())
        } else {
            band
        }
    } else {
        band.rounded(theme::radius_small())
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
    };
    indented(depth)
        .child(div().flex_none().w(px(STATUS)).pl_2().children(status))
        .child(
            band.child(title)
                .child(sentence)
                .children(also)
                .child(progress)
                .children(numbers)
                .child(end)
                .child(edit),
        )
}

fn launch(owner: &Node, row: &honeypot_view::board::Row, cx: &mut Context<Shell>) -> Stateful<Div> {
    let id = row.task.id.clone();
    square_button(
        SharedString::from(format!("tree-launch-{}-{id}", owner.key())),
        AppIcon::Play,
        vec![tr("ui.board.act.launch")],
        SquareKind::Outline,
    )
    .size(px(34.))
    .on_click(cx.listener(move |this, _, _, cx| {
        cx.stop_propagation();
        this.launch = Some(LaunchDialog::for_task(&id, &this.store));
        cx.notify();
    }))
}

/// Changes the task in a window, over the tree.
fn edit_button(
    owner: &Node,
    row: &honeypot_view::board::Row,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let id = row.task.id.clone();
    let title = row.task.title.clone();
    square_button(
        SharedString::from(format!("tree-edit-{}-{id}", owner.key())),
        AppIcon::Edit,
        vec![trf("ui.tree.edit_task", &[("name", title)])],
        SquareKind::Ghost,
    )
    .size(px(34.))
    .on_click(cx.listener(move |this, _, _, cx| {
        cx.stop_propagation();
        prepare::dialog::open(this, id.clone(), cx);
    }))
}

/// "3 finished": they stay folded until a click.
pub(super) fn finished(
    depth: usize,
    owner: &Node,
    count: usize,
    open: bool,
    cx: &mut Context<Shell>,
) -> Div {
    let key = owner.done_key();
    let label = trn("ui.tree.finished", count);
    let chevron = if open {
        AppIcon::ChevronDown
    } else {
        AppIcon::ChevronRight
    };
    let line = focusable(
        div()
            .id(SharedString::from(format!("tree-{key}")))
            .flex()
            .items_center()
            .gap_2()
            .h(px(32.))
            .px_2()
            .rounded(theme::radius_small())
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(label.clone())
            .aria_expanded(open)
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .on_click(cx.listener(move |_, _, _, cx| fold(key.clone(), !open, cx))),
    )
    .child(status_dot(Some(theme::SUCCESS)))
    .child(muted(label))
    .child(icon_colored(chevron, ICON_SMALL, theme::TEXT_SUBTLE));
    indented(depth).min_h(px(TASK)).child(line)
}
