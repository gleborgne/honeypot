//! The first task that waits for the human: a large yellow card, with what one needs to answer
//! without opening it. The only strong yellow of the Board.

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::actions::{self, Look};
use super::asked::reveal;
use super::card_head::{frame, new_badge, told};
use super::{Drawn, counts, held, measure, mono_label};
use crate::app::Shell;
use crate::screens::decisions::sending;
use crate::screens::{machine_notice, project_sheet};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{self, ChipKind, Row, chip_icon, chips, is_new, linked_text, phone};

/// The lines of its sentence, then of what the agent said last.
const ASKED_LINES: usize = 4;
const SAID_LINES: usize = 3;

pub(super) fn card(drawn: &Drawn, row: &Row, cx: &mut Context<Shell>) -> Stateful<Div> {
    let (shell, task) = (drawn.shell, &row.task);
    let back = shell.queue.back_on.as_ref() == Some(&task.id);
    frame(drawn, row)
        .gap(px(12.))
        .p(px(24.))
        .bg(c(theme::HONEY))
        .border_color(c(theme::HONEY))
        .text_color(c(theme::ON_ACCENT))
        .when(back, |card| {
            card.child(reveal(&shell.queue.back_hidden, &shell.board.scroll))
        })
        .child(kind(drawn, row))
        .child(
            div()
                .font_family(theme::display())
                .text_size(theme::text_page_title())
                .line_height(relative(1.15))
                .font_weight(FontWeight::BOLD)
                .line_clamp(2)
                .text_ellipsis()
                .child(task.title.clone()),
        )
        .children(words(drawn, row))
        .children(
            board::synthesis::warning(row)
                .map(|s| div().font_weight(FontWeight::SEMIBOLD).child(s)),
        )
        .children(board::synthesis::parallel(row).map(|s| quiet().child(s)))
        .children(facts(drawn, row))
        .children(held::line(shell, &task.id, true, cx))
        .child(div().flex_grow(1.))
        .child(buttons(drawn, row, cx))
        .child(last(drawn, row, cx))
}

fn quiet() -> Div {
    div()
        .text_size(theme::text_secondary())
        .text_color(c(theme::ON_ACCENT_MUTED))
}

/// "Review, waiting for 5 h", and "New".
fn kind(drawn: &Drawn, row: &Row) -> Div {
    let new = is_new(row, &drawn.scene, drawn.visit);
    quiet()
        .flex()
        .items_center()
        .gap_2()
        .child(icon(board::kind_icon(row), ICON))
        .child(div().flex_1().min_w_0().child(board::kind_since(row)))
        .children(new.then(|| {
            new_badge()
                .bg(c(theme::HONEY_FULL))
                .text_color(c(theme::ON_ACCENT))
        }))
}

/// What is asked, then the last words of the agent when they say something else.
fn words(drawn: &Drawn, row: &Row) -> Vec<Div> {
    let say = board::sentence(row, &drawn.scene);
    let said = phone::stands(row, &drawn.scene).say;
    let said = said.filter(|said| said.whole() != say.whole());
    let asked = div()
        .text_size(theme::text_heading())
        .line_height(relative(1.45))
        .line_clamp(ASKED_LINES)
        .text_ellipsis()
        .child(told(&say, theme::ON_ACCENT));
    let said = said.map(|said| {
        quiet()
            .text_size(theme::text_body())
            .line_height(relative(1.5))
            .line_clamp(SAID_LINES)
            .text_ellipsis()
            .child(said.whole())
    });
    [asked].into_iter().chain(said).collect()
}

/// "148 tests passed", "14 files": one line each.
fn facts(drawn: &Drawn, row: &Row) -> Option<Div> {
    let say = board::sentence(row, &drawn.scene);
    let tests = phone::stands(row, &drawn.scene).tests;
    let tests = tests
        .filter(|_| board::synthesis::warning(row).is_none())
        .map(|tests| (AppIcon::Tests, tests));
    let chips = chips(row, &drawn.scene, say.kind).into_iter();
    // Its last action is over, and the plan has its bar.
    let chips = chips.filter(|chip| {
        !matches!(
            chip.kind,
            ChipKind::Action | ChipKind::NoPlan | ChipKind::Tests
        )
    });
    let chips = chips.map(|chip| {
        let sign = chip_icon(chip.kind, &row.task).unwrap_or(AppIcon::Asking);
        (sign, chip.text)
    });
    let facts: Vec<_> = tests.into_iter().chain(chips).collect();
    if facts.is_empty() {
        return None;
    }
    let lines = facts.into_iter().map(|(sign, text)| {
        div()
            .flex()
            .items_center()
            .gap_2()
            .min_w_0()
            .child(icon(sign, ICON).flex_none())
            .child(div().min_w_0().truncate().child(text))
    });
    Some(div().flex().flex_col().gap(px(6.)).children(lines))
}

fn buttons(drawn: &Drawn, row: &Row, cx: &mut Context<Shell>) -> Div {
    let shell = drawn.shell;
    let actions = actions::of(shell, row, Look::ON_HONEY, cx);
    let others = Some(row.others_to_decide()).filter(|n| *n > 0 && row.decision.is_some());
    let line = div().flex().flex_wrap().items_center().gap_2();
    let sent = match &row.decision {
        Some(decision) => decision.id.as_str(),
        None => row.task.id.as_str(),
    };
    // What became of the last answer has its own colours, not made for yellow.
    let told =
        sending::busy_line(shell, sent).is_some() || sending::failed_line(shell, sent).is_some();
    let line = if told {
        line.p_3().rounded(theme::radius()).bg(c(theme::SURFACE))
    } else {
        line
    };
    let open = actions.open.map(|_| {
        let task = row.task.id.clone();
        card_button(button_with_icon(
            format!("open-{task}"),
            AppIcon::OpenTask,
            tr("ui.board.act.open"),
            BtnKind::Honey,
        ))
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            this.open_task(&task, window, cx);
        }))
    });
    line.children(actions.answers)
        .children(open)
        .children(others.map(|others| quiet().child(trn("ui.board.more", others))))
}

fn last(drawn: &Drawn, row: &Row, cx: &mut Context<Shell>) -> Div {
    let task = &row.task;
    let measure = board::measure(row);
    let project = Some(linked_text(task)).filter(|project| !project.is_empty());
    let project = project.map(|project| {
        let words = mono_label(project)
            .max_w(relative(0.4))
            .text_color(c(theme::ON_ACCENT_MUTED));
        project_sheet::project_label(drawn.shell, task, "first", words, cx)
    });
    let machine = machine_notice::badge(&drawn.shell.store, &task.id);
    let faded = drawn.cut_for(&task.id).is_some();
    let bar = measure.as_ref().map(measure::bar_on_honey);
    div()
        .flex()
        .items_center()
        .gap_3()
        .min_h(px(18.))
        .children(project)
        .children(machine.map(|badge| badge.text_color(c(theme::ON_ACCENT_MUTED))))
        .children(bar.map(|bar| bar.opacity(if faded { FADED } else { 1. })))
        .children(
            measure
                .as_ref()
                .map(|m| measure::words_in(m, theme::ON_ACCENT_MUTED)),
        )
        .children(measure.is_none().then(|| div().flex_1()))
        .children(
            task.status
                .is_some()
                .then(|| counts(task).text_color(c(theme::ON_ACCENT_MUTED))),
        )
}
