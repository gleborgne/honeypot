//! The large cards of the tasks in progress, when only a few move: there is room to say what
//! happens now, the steps around it and what was asked. What goes in them is worked out in
//! `honeypot_view::board_layout`.

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::{counts, group_color, mono_label, noted};
use crate::app::Shell;
use crate::screens::machine_notice;
use crate::screens::task_tip::with_task_tip_under;
use crate::store::Away;
use honeypot_client::board::BoardTask;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Row, Tone, linked_text};
use honeypot_view::board_layout::{NearSteps, Segment, asked, near_steps, segments, speaker};
use honeypot_view::task_mark::has_progress;

/// With less room than that for each, the parts of a card go under one another.
const PART_MIN: f32 = 280.;

/// The documents named on a card; the others are counted.
const DOCUMENTS: usize = 3;

pub(super) fn grid(shell: &Shell, rows: &[Row], columns: u16, cx: &mut Context<Shell>) -> Div {
    let mut cards = div().grid().grid_cols(columns).gap_4();
    for row in rows {
        cards = cards.child(with_task_tip_under(card(shell, row, cx), row, shell, cx));
    }
    cards
}

fn card(shell: &Shell, row: &Row, cx: &mut Context<Shell>) -> Stateful<Div> {
    let task = &row.task;
    // Its machine does not answer: what is shown may be over.
    let silent = shell.store.silent_place(&task.id);
    let id = task.id.clone();
    let near = near_steps(row);
    let shape = div()
        .id(format!("card-{}", task.id))
        .flex()
        .flex_col()
        .min_w_0()
        .gap_3()
        .px(px(22.))
        .py(px(18.))
        .rounded(theme::radius_section())
        .border_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE))
        .cursor_pointer()
        .role(Role::Button)
        .aria_label(task.title.clone())
        .hover(|s| s.bg(c(theme::SURFACE_SOFT)))
        .on_click(cx.listener(move |this, _, window, cx| this.open_task(&id, window, cx)));
    let shape = match silent {
        Some(_) => machine_notice::stale(shape),
        None => shape,
    };
    focusable(shape)
        .child(
            div()
                .flex()
                .gap_3()
                .child(
                    div()
                        .flex_none()
                        .pt(px(8.))
                        .child(status_dot(silent.is_none().then(|| group_color(row.group)))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .line_clamp(2)
                        .text_ellipsis()
                        .text_size(theme::text_heading())
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(task.title.clone()),
                )
                .child(muted(row.when.clone()).flex_none().pt(px(3.))),
        )
        .child(progress(shell, row))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_x(px(32.))
                .gap_y_4()
                .pt_1()
                .child(now(row, silent))
                .children(near.map(steps))
                .children(request(task)),
        )
}

/// The project, the steps as one bar, and who works on it.
fn progress(shell: &Shell, row: &Row) -> Div {
    let task = &row.task;
    let color = match shell.store.silent_place(&task.id) {
        Some(_) => theme::PLACEHOLDER,
        None => theme::RUNNING,
    };
    let pieces = task.progress.as_ref().and_then(segments);
    let bar = match pieces.filter(|_| has_progress(row)) {
        Some(pieces) => div()
            .flex()
            .gap(px(3.))
            .children(pieces.into_iter().map(|piece| {
                let bar = div().flex_1().h(px(6.)).rounded_full();
                match piece {
                    Segment::Done => bar.bg(c(color)),
                    Segment::Now => bar.bg(c(color)).opacity(0.45),
                    Segment::Todo => bar.bg(c(theme::BORDER)),
                }
            })),
        // Unknown: the room stays, the empty bar does not.
        None => progress_bar(row.done, color).when(!has_progress(row), |bar| bar.invisible()),
    };
    div()
        .flex()
        .items_center()
        .gap_3()
        .child(mono_label(linked_text(task)).max_w(relative(0.4)))
        .children(machine_notice::badge(&shell.store, &task.id))
        .child(bar.flex_1())
        .child(muted(row.progress.clone()).flex_none())
        .child(counts(task))
}

fn part(title: &str) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(PART_MIN))
        .gap_1p5()
        .child(section_label(tr(title)))
}

/// `silent`: its machine, when it does not answer.
fn now(row: &Row, silent: Option<&Away>) -> Div {
    let alert = silent.is_none() && row.tone == Tone::Alert;
    let sentence = div()
        .flex_1()
        .min_w_0()
        .line_height(px(22.))
        .line_clamp(4)
        .text_ellipsis()
        .when(alert, |text| text.text_color(c(theme::DANGER)))
        .when(silent.is_some(), |text| {
            text.text_color(c(theme::TEXT_SUBTLE))
        })
        .child(row.sentence.clone());
    part("ui.board.part.now")
        .child(
            div()
                .flex()
                .gap_1p5()
                .children(alert.then(|| {
                    div()
                        .pt(px(3.))
                        .child(icon_colored(AppIcon::Stuck, ICON_SMALL, theme::DANGER))
                }))
                .child(sentence),
        )
        // An alert is about the task, not the words of this agent.
        .children(
            speaker(&row.task)
                .filter(|_| !alert && silent.is_none())
                .map(|name| noted(AppIcon::Agent, name)),
        )
        .children(silent.and_then(machine_notice::last_news))
}

fn steps(near: NearSteps) -> Div {
    let line = |name: AppIcon, color: theme::Color, text: String, strong: bool| {
        div()
            .flex()
            .items_center()
            .gap_2()
            .line_height(px(22.))
            .child(
                div()
                    .flex_none()
                    .child(icon_colored(name, ICON_SMALL, color)),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .when(!strong, |text| text.text_color(c(theme::TEXT_SUBTLE)))
                    .child(text),
            )
    };
    let NearSteps { before, now, after } = near;
    part("ui.board.part.steps")
        .children(before.map(|text| line(AppIcon::Check, theme::SUCCESS, text, false)))
        .children(now.map(|text| line(AppIcon::Play, theme::RUNNING, text, true)))
        .children(after.map(|text| line(AppIcon::CircleTodo, theme::TEXT_SUBTLE, text, false)))
}

/// What the human asked, and the documents written since. `None`: neither says more than the title.
fn request(task: &BoardTask) -> Option<Div> {
    let text = asked(task);
    let names = &task.document_names;
    if text.is_none() && names.is_empty() {
        return None;
    }
    let title = match text {
        Some(_) => "ui.board.part.asked",
        None => "ui.board.part.documents",
    };
    let documents = (!names.is_empty()).then(|| {
        let more = names.len().saturating_sub(DOCUMENTS);
        div()
            .flex()
            .flex_wrap()
            .gap_x_4()
            .gap_y_1()
            .children(
                names
                    .iter()
                    .take(DOCUMENTS)
                    .map(|document| noted(AppIcon::FileRead, document.title.clone())),
            )
            .children((more > 0).then(|| muted(format!("+{more}"))))
    });
    Some(
        part(title)
            .children(text.map(|text| {
                div()
                    .line_height(px(22.))
                    .line_clamp(3)
                    .text_ellipsis()
                    .text_color(c(theme::TEXT_STRONG_MUTED))
                    .child(text)
            }))
            .children(documents),
    )
}
