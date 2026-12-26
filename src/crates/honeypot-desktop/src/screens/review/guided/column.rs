//! The left column of the guided review: what the batch did, the requests, the rest of the code,
//! then what the review without a guide shows too (comments, criteria, folders).

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::super::comments::comment_list;
use super::super::previous::previous_list;
use super::super::remark_place::marked;
use super::super::verdict_and_files::verdict_banner;
use super::super::worktrees;
use super::screen::{Shown, back, small_words, title_text};
use super::{change, request, select, show_whole};
use crate::app::Shell;
use crate::screens::{agent_review, thread};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::markdown::markdown;
use honeypot_ui::theme::{self, c};
use honeypot_view::review::{BatchBlock, CriteriaList, Panel, RestList, RestRow, Selected};
use honeypot_view::tabs::Tab;
use honeypot_view::thread::{BatchFact, Opens};

/// The bar at the left of what is selected.
const BAR: f32 = 3.;

pub(super) fn render(
    shell: &Shell,
    shown: &Shown,
    window: &Window,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let column = &shown.column;
    let title = shell.review.guided.open.as_ref();
    let title = title.and_then(|open| shell.store.board_task(&open.task));
    let title = title.map(|task| task.title.clone()).unwrap_or_default();
    let head = div()
        .flex()
        .flex_none()
        .items_start()
        .gap_3()
        .child(back(shell, cx))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(title_text(&title))
                .child(small_words(column.subtitle.clone())),
        );
    let old = shell.review.review.as_deref();
    let split = shell.review.changes.is_split(window);
    let mut all: Vec<AnyElement> = vec![head.into_any_element()];
    all.extend((column.batch.as_ref()).map(|block| batch(shell, block, cx).into_any_element()));
    all.extend((column.requests.as_ref()).map(|list| {
        section(&list.title, &list.count)
            .child(request::list(shell, shown, list, cx))
            .into_any_element()
    }));
    all.extend((column.rest.as_ref()).map(|list| {
        section(&list.title, &list.count)
            .child(rest(shown, list, cx))
            .into_any_element()
    }));
    all.extend(
        (column.criteria.as_ref())
            .map(|list| criteria(shell, list, "guided-criterion", cx).into_any_element()),
    );
    if !shell.review.comments.list.is_empty() {
        let list = comment_list(&shell.review, shown.can_answer, split, cx);
        all.extend(list.map(IntoElement::into_any_element));
    }
    let previous = previous_list(&shell.review, split, cx);
    all.extend(previous.map(IntoElement::into_any_element));
    if let Some(old) = old.filter(|old| !old.worktrees.is_empty()) {
        let cards = section(&tr("ui.review.worktree"), "").child(worktrees::cards(shell, old, cx));
        all.push(cards.into_any_element());
    }
    div()
        .id("review-left")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .track_scroll(&shell.review.guided.scroll)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(18.))
                .px_5()
                .pt(px(18.))
                .pb_5()
                .children(all),
        )
}

/// A title, how many, then what is under them.
fn section(title: &str, count: &str) -> Div {
    div().flex().flex_col().gap_2().child(
        div()
            .flex()
            .flex_wrap()
            .gap_x_2()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title.to_owned()),
            )
            .children((!count.is_empty()).then(|| {
                div()
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(count.to_owned())
            })),
    )
}

pub(super) fn block() -> Div {
    div()
        .flex()
        .flex_col()
        .rounded(theme::radius_section())
        .border_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE))
}

/// Where a line is in its card: the first and the last follow its round corners.
#[derive(Clone, Copy)]
pub(super) struct Edge {
    pub first: bool,
    pub last: bool,
}

/// The line of a list that can be chosen: a rule above it, a bar when it is.
pub(super) fn line(id: SharedString, edge: Edge, on: bool) -> Stateful<Div> {
    let inside = theme::radius_section() - px(1.);
    let line = div().id(id).relative().w_full();
    let line = line.when(edge.first, |line| line.rounded_t(inside));
    let line = line.when(edge.last, |line| line.rounded_b(inside));
    let line = if edge.first {
        line
    } else {
        line.border_t_1().border_color(c(theme::BORDER))
    };
    if !on {
        return line;
    }
    line.bg(c(theme::SURFACE_SOFT)).child(
        // Straight: it stops where a round corner of the card begins.
        div()
            .absolute()
            .left_0()
            .w(px(BAR))
            .top(if edge.first { inside } else { px(0.) })
            .bottom(if edge.last { inside } else { px(0.) })
            .bg(c(theme::TEXT)),
    )
}

/// An icon and its words, small, on one line.
pub(super) fn sign(icon: AppIcon, color: theme::Color, text: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .min_w_0()
        .child(
            div()
                .flex_none()
                .child(icon_colored(icon, ICON_SMALL, color)),
        )
        .child(div().min_w_0().child(text.into()))
}

fn batch(shell: &Shell, batch: &BatchBlock, cx: &mut Context<Shell>) -> Div {
    // The number is quieter than the words before it.
    let (name, number) = match batch.title.rsplit_once(' ') {
        Some((name, number)) if number.chars().all(|c| c.is_ascii_digit()) => (name, number),
        _ => (batch.title.as_str(), ""),
    };
    let head = div()
        .flex()
        .items_center()
        .gap_2()
        .font_weight(FontWeight::SEMIBOLD)
        .child(name.to_owned())
        .child(
            div()
                .flex_1()
                .text_color(c(theme::TEXT_SUBTLE))
                .child(number.to_owned()),
        )
        .child(small_words(batch.took.clone()));
    let words = batch.text.iter().enumerate().map(|(n, text)| {
        div()
            .min_w_0()
            .child(markdown(("guided-batch", n), text.clone()).selectable(true))
    });
    let rows = batch.rows.iter().map(|row| {
        let lines = row.lines.iter().map(|line| {
            let answer = line
                .answer
                .clone()
                .map(|answer| div().font_weight(FontWeight::SEMIBOLD).child(answer));
            div()
                .flex()
                .flex_wrap()
                .gap_x_2()
                .child(line.text.clone())
                .children(answer)
                .children(line.when.clone().map(small_words))
        });
        div()
            .text_size(theme::text_secondary())
            .child(small_words(row.label.clone()))
            .children(lines)
    });
    let facts = (batch.facts.iter().enumerate()).map(|(n, one)| fact(shell, n, one, cx));
    let facts: Vec<AnyElement> = facts.collect();
    let facts = (!facts.is_empty()).then(|| {
        div()
            .flex()
            .flex_wrap()
            .gap_x(px(14.))
            .gap_y_1()
            .pt(px(9.))
            .border_t_1()
            .border_color(c(theme::BORDER))
            .text_size(theme::text_secondary())
            .children(facts)
    });
    let old = shell.review.review.as_deref();
    let verdict = old.and_then(|old| old.verdict.as_ref());
    let task = shell.review.guided.open.as_ref().map(|open| &open.task);
    let said = task.and_then(|task| agent_review::in_review(shell, task, cx));
    let reviewer = batch.reviewer.as_ref().map(|said| {
        let (icon, color) = match said.good {
            true => (AppIcon::CircleCheck, theme::SUCCESS),
            false => (AppIcon::CircleAlert, theme::DANGER),
        };
        let open = focusable(
            div()
                .id("guided-verdict")
                .cursor_pointer()
                .underline()
                .rounded(theme::radius_tiny())
                .role(Role::Button)
                .aria_label(said.open.clone())
                .aria_expanded(shell.review.guided.verdict),
        )
        .child(said.open.clone())
        .on_click(cx.listener(|shell, _, _, cx| {
            shell.review.guided.verdict = !shell.review.guided.verdict;
            cx.notify();
        }));
        div()
            .flex()
            .items_start()
            .gap(px(6.))
            .text_size(theme::text_secondary())
            .child(
                div()
                    .flex_none()
                    .pt(px(3.))
                    .child(icon_colored(icon, ICON_SMALL, color)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x_1()
                    .min_w_0()
                    .child(said.text.clone())
                    .child(open),
            )
    });
    block()
        .gap_2()
        .px_4()
        .py(px(14.))
        .child(head)
        .children(words)
        .child(small_words(batch.author.clone()))
        .children(rows)
        .children(facts)
        .children(reviewer)
        .children(
            (shell.review.guided.verdict && batch.reviewer.is_some())
                .then(|| said.unwrap_or_else(|| verdict_banner(verdict))),
        )
}

fn fact(shell: &Shell, n: usize, fact: &BatchFact, cx: &mut Context<Shell>) -> AnyElement {
    let icon = match (&fact.opens, fact.passed) {
        (_, Some(true)) => AppIcon::CircleCheck,
        (_, Some(false)) => AppIcon::CircleX,
        (Some(Opens::BatchFiles(_) | Opens::TaskFiles), _) => AppIcon::FileWrite,
        (Some(Opens::Document { .. } | Opens::File(_)), _) => AppIcon::FileRead,
        _ => AppIcon::Points,
    };
    let color = match fact.passed {
        Some(false) => theme::DANGER,
        _ => theme::TEXT,
    };
    let shown = sign(icon, color, fact.text.clone());
    let opens = fact.opens.clone();
    let task = shell.review.guided.open.as_ref().map(|open| &open.task);
    let (Some(opens), Some(task)) = (opens, task.cloned()) else {
        return shown.into_any_element();
    };
    focusable(
        shown
            .id(("guided-fact", n))
            .cursor_pointer()
            .rounded(theme::radius_tiny())
            .role(Role::Link)
            .aria_label(fact.text.clone())
            .hover(|s| s.underline()),
    )
    .on_click(cx.listener(move |shell, _, window, cx| match &opens {
        Opens::BatchFiles(_) | Opens::TaskFiles | Opens::File(_) => show_whole(shell, true, cx),
        Opens::Document { name, .. } | Opens::Items { document: name } => {
            shell.open_task(&task, window, cx);
            thread::open_tab(shell, Tab::Document(name.clone()), cx);
        }
        Opens::Points(numbers) => {
            let open = shell.review.guided.open.as_ref();
            let point = open.and_then(|open| {
                let mut requests = open.guide.requests.iter();
                requests.find(|request| numbers.contains(&request.number))
            });
            if let Some(point) = point.map(|request| request.point) {
                select(shell, Selected::Request(point), cx);
            }
        }
    }))
    .into_any_element()
}

fn rest(shown: &Shown, list: &RestList, cx: &mut Context<Shell>) -> Div {
    let quiet = shown.panel == Some(Panel::Corrections);
    let end = list.rows.len();
    let rows: Vec<_> = (list.rows.iter().enumerate())
        .map(|(n, row)| {
            let edge = Edge {
                first: n == 0,
                last: n + 1 == end && list.note.is_none(),
            };
            part(row, edge, row.selected && !quiet, cx)
        })
        .collect();
    let note = list.note.clone().map(|note| {
        small_words(note)
            .px_4()
            .py_2()
            .border_t_1()
            .border_color(c(theme::BORDER))
    });
    block().overflow_hidden().children(rows).children(note)
}

fn part(row: &RestRow, edge: Edge, on: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let selected = Selected::Code(row.class);
    let id = SharedString::from(format!("guided-part-{:?}", row.class));
    focusable(line(id, edge, on))
        .min_h(px(38.))
        .px_4()
        .py_1()
        .flex()
        .items_center()
        .gap(px(10.))
        .cursor_pointer()
        .role(Role::Button)
        .aria_label(format!("{}, {}", row.label, row.count))
        .aria_selected(row.selected)
        .hover(|s| s.bg(c(theme::SURFACE_SOFT)))
        .child(icon_colored(row.icon, ICON, theme::TEXT))
        .child(div().flex_1().min_w_0().child(row.label.clone()))
        .children(row.by_hand.clone().map(small_words))
        .child(small_words(row.count.clone()).flex_none())
        .on_click(cx.listener(move |shell, _, _, cx| select(shell, selected, cx)))
}

/// What an agent said of each criterion.
fn criteria(shell: &Shell, list: &CriteriaList, id: &str, cx: &mut Context<Shell>) -> Div {
    let rows: Vec<_> = (1..)
        .zip(&list.rows)
        .map(|(n, row)| {
            let row = request::criterion(row, format!("{id}-{n}"), cx);
            marked(shell, n, div(), cx).child(row)
        })
        .collect();
    let card = block().px_4().py_3().gap(px(10.)).children(rows);
    section(&list.title, &list.count).child(card)
}

/// Shows, or folds, the requests that did not change.
pub(super) fn unfold(shell: &mut Shell, cx: &mut Context<Shell>) {
    change(shell, cx, |open| {
        open.writing.unfolded = !open.writing.unfolded;
    });
}
