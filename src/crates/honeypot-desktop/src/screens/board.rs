//! The Board ("Tableau"): every task at a glance, in groups that fold. What waits for the human
//! comes first, as cards that take the answer on the spot; then the work in progress, as cards
//! too, and the finished tasks as rows. The tasks kept for later stay out of the way, in a drawer
//! at the bottom.
//! The groups, sentences and numbers come from `honeypot_view::board`.

use gpui_kit::*;
use jiff::Timestamp;

use crate::app::{Route, Shell};
use crate::prefs;
use crate::screens::{concierge, row_actions};
use honeypot_client::board::BoardTask;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::layout::viewport_width;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Board, Group, Row, Tone};

mod cards;
mod groups;
mod later;

pub use groups::{group_color, group_heading};
pub use later::proposal_view;

#[derive(Default)]
pub struct BoardState {
    scroll: ScrollHandle,
    /// The list of the drawer "For later".
    later_scroll: ScrollHandle,
}

pub fn render(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let board = honeypot_view::board::board(
        &shell.store.board,
        &shell.store.tasks,
        &shell.store.inbox,
        shell.project.as_ref(),
        Timestamp::now(),
    );
    let width = viewport_width(window);
    let side = if width < 1100. { 24. } else { 64. };
    let content = width - 2. * side;

    let head = div()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .child(
            div()
                .min_w_0()
                .text_size(px(28.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(board.title()),
        )
        .child(shell.project_filter(true, cx));

    let mut page = div()
        .flex()
        .flex_col()
        .gap(px(28.))
        .px(px(side))
        .pt(px(28.))
        .pb(px(40.))
        .child(head)
        .children(concierge::home_panel(shell, cx));

    for group in Group::ALL {
        let rows = board.rows(group);
        // "For later" is the drawer under the page.
        if group == Group::Later || rows.is_empty() {
            continue;
        }
        let tools = (group == Group::YourTurn)
            .then(|| cards::resume_all(shell, rows, cx))
            .flatten();
        let body = prefs::group_open(group).then(|| match group {
            Group::DoneToday | Group::DoneEarlier | Group::Closed => table(rows, content, cx),
            _ => cards::grid(rows, content, cx),
        });
        page = page.child(
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(group_heading(group, rows.len(), cx).text_size(px(16.)))
                        .children(tools),
                )
                .children(body),
        );
    }
    if board == Board::default() {
        page = page.child(empty(shell, cx));
    }

    div()
        .size_full()
        .flex()
        .flex_col()
        .child(
            div()
                .id("board")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&shell.board.scroll)
                .child(page),
        )
        .children(later::drawer(shell, &board, side, content, cx))
        .into_any_element()
}

fn empty(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let text = if shell.project.is_some() {
        tr("ui.board.empty.filtered")
    } else {
        tr("ui.board.empty.title")
    };
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap_3()
        .py(px(80.))
        .child(empty_state_icon(AppIcon::NavBoard, text))
        .child(
            tall(button_with_icon(
                "board-first",
                AppIcon::Plus,
                tr("ui.header.new_task"),
                BtnKind::Primary,
            ))
            .on_click(cx.listener(|this, _, window, cx| this.go(Route::NewTask, window, cx))),
        )
}

// ---------------------------------------------------------------- shared pieces

/// "inwink-front", "inwink-front +1": the projects of a task.
pub fn projects_text(task: &BoardTask) -> String {
    let Some(first) = task.projects.first() else {
        return tr("ui.board.no_project").into();
    };
    let name = task
        .project_name
        .clone()
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| first.to_string());
    match task.projects.len() {
        1 => name,
        n => format!("{name} +{}", n - 1),
    }
}

pub fn mono_label(text: impl Into<SharedString>) -> Div {
    div()
        .min_w_0()
        .truncate()
        .font_family(theme::MONO)
        .text_size(px(theme::TEXT_META))
        .text_color(c(theme::TEXT_SUBTLE))
        .child(text.into())
}

/// The agents at work and the worktrees of a task, each with its icon.
pub fn counts(task: &BoardTask) -> Div {
    let part = |what: &str, name: AppIcon, n: usize, tip: SharedString| {
        with_tooltip(
            div()
                .id(format!("count-{what}-{}", task.id))
                .flex()
                .items_center()
                .gap_1p5()
                .child(icon(name, ICON_SMALL))
                .child(n.to_string()),
            tip,
        )
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_3()
        .text_size(px(theme::TEXT_SECONDARY))
        .text_color(c(theme::TEXT_SUBTLE))
        .child(part(
            "agents",
            AppIcon::Agent,
            task.agents,
            trn("ui.board.agents", task.agents),
        ))
        .child(part(
            "worktrees",
            AppIcon::Branch,
            task.worktrees,
            trn("ui.board.worktrees", task.worktrees),
        ))
}

// ---------------------------------------------------------------- finished tasks

fn table(rows: &[Row], content: f32, cx: &mut Context<Shell>) -> Div {
    let mut list = div()
        .flex()
        .flex_col()
        .overflow_hidden()
        .bg(c(theme::SURFACE))
        .border_1()
        .border_color(c(theme::BORDER))
        .rounded(theme::radius_section());
    for (ix, row) in rows.iter().enumerate() {
        list = list.child(divided(row_view(row, content, cx), ix > 0));
    }
    list
}

pub(super) fn divided<E: Styled>(row: E, line: bool) -> E {
    if line {
        row.border_t_1().border_color(c(theme::BORDER))
    } else {
        row
    }
}

fn row_view(row: &Row, content: f32, cx: &mut Context<Shell>) -> Stateful<Div> {
    let task = &row.task;
    let id = task.id.clone();
    let sentence = div()
        .id(format!("say-{}", task.id))
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap_1p5()
        .children(
            (row.tone == Tone::Alert)
                .then(|| icon_colored(AppIcon::Stuck, ICON_SMALL, theme::DANGER)),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_color(c(match row.tone {
                    Tone::Plain => theme::TEXT_STRONG_MUTED,
                    Tone::Alert => theme::DANGER,
                }))
                .child(row.sentence.clone()),
        );
    focusable(
        div()
            .id(format!("row-{}", task.id))
            .flex()
            .items_center()
            .gap_4()
            .min_h(px(48.))
            .px(px(18.))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(task.title.clone())
            .hover(|s| s.bg(c(theme::SURFACE_SOFT)))
            .on_click(cx.listener(move |this, _, window, cx| this.open_task(&id, window, cx))),
    )
    .child(
        div()
            .flex()
            .flex_none()
            .items_baseline()
            .gap(px(10.))
            .w(px((content * 0.29).max(220.)))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(task.title.clone()),
            )
            .child(mono_label(projects_text(task)).flex_shrink_0()),
    )
    .child(with_tooltip(sentence, row.sentence.clone().into()))
    .child(
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(10.))
            .w(px(200.))
            .child(
                progress_bar(row.done, theme::SUCCESS)
                    .w(px(84.))
                    .flex_none(),
            )
            .child(muted(row.progress.clone()).whitespace_nowrap()),
    )
    .child(
        muted(row.when.clone())
            .flex()
            .flex_none()
            .justify_end()
            .w(px(72.))
            .whitespace_nowrap(),
    )
    .child(
        row_actions::icons(row, cx)
            .justify_end()
            .w(px(3. * ICON_BUTTON)),
    )
}
