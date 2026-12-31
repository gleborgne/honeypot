//! What waits for the user in the project, what goes on without them, and where it stands.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use honeypot_core::{ProjectId, TaskId};

use super::{Open, edit_project, leave, loading, parts, turn_to};
use crate::app::{Route, Shell};
use crate::screens::board::measure;
use crate::task_windows;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::project_sheet::Page;
use honeypot_view::project_sheet::overview::{
    Moves, Overview, Waits, overview, repo_words, week_words,
};
use honeypot_view::viewmodel::{TagKind, scheduled_when};

pub(super) fn render(shell: &Shell, open: &Open, cx: &mut Context<Shell>) -> Div {
    let shown = overview(&shell.store.scene(), &open.project, &open.said);
    div()
        .children(description(open, cx))
        .child(waits(&shown, cx))
        .child(moves(shell, &shown, cx))
        .child(facts(open, cx))
}

fn description(open: &Open, cx: &mut Context<Shell>) -> Option<Div> {
    let said = open.said.overview.as_ref()?;
    let text = said.description.clone().filter(|t| !t.trim().is_empty());
    Some(match text {
        Some(text) => div()
            .max_w(px(760.))
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .child(text),
        None => div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(muted(tr("ui.sheet.no_description")))
            .child(
                low(button(
                    "sheet-describe",
                    tr("ui.sheet.no_description.add"),
                    BtnKind::Secondary,
                ))
                .on_click(cx.listener(|this, _, window, cx| edit_project(this, window, cx))),
            ),
    })
}

fn waits(shown: &Overview, cx: &mut Context<Shell>) -> Div {
    let mut part = parts::part(parts::title(shown.waits_title()));
    for (n, wait) in shown.waits.iter().enumerate() {
        part = part.child(wait_line(n, wait, cx));
    }
    part.children((shown.more_waits > 0).then(|| {
        let text = trn("ui.sheet.waits.more", shown.more_waits);
        to_board("sheet-more-waits", text, cx)
    }))
}

fn wait_line(n: usize, wait: &Waits, cx: &mut Context<Shell>) -> Div {
    let act = |label: &str, kind| {
        let id = SharedString::from(format!("sheet-wait-{n}"));
        card_button(button(id, tr(label), kind))
    };
    let (sign, words, button) = match wait {
        Waits::Task {
            task,
            title,
            text,
            review,
            sign,
        } => {
            let label = if *review {
                "ui.sheet.waits.review"
            } else {
                "ui.sheet.waits.task"
            };
            let task = task.clone();
            let go = act(label, BtnKind::Primary).on_click(
                cx.listener(move |this, _, window, cx| show_task(this, &task, window, cx)),
            );
            (*sign, parts::words(title.clone(), text.clone()), go)
        }
        Waits::Pull { title, text } => {
            let go = act("ui.sheet.waits.pull", BtnKind::Secondary)
                .on_click(cx.listener(|this, _, _, cx| turn_to(this, Page::Pulls, cx)));
            let words = parts::words(title.clone(), text.clone());
            (AppIcon::PullRequest, words, go)
        }
        Waits::Facts(count) => {
            let go = act("ui.sheet.waits.facts", BtnKind::Secondary)
                .on_click(cx.listener(|this, _, _, cx| turn_to(this, Page::Memory, cx)));
            let title = trn("ui.sheet.waits.facts.title", *count);
            let words = parts::words(title, tr("ui.sheet.waits.facts.text"));
            (AppIcon::Memory, words, go)
        }
    };
    parts::line(true)
        .child(parts::sign(sign, true))
        .child(words)
        .child(button)
}

/// The Board, on this project.
fn show_board(
    shell: &mut Shell,
    project: Option<ProjectId>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let there = project.clone();
    let elsewhere = shell.within.is_some() && shell.within != project;
    if elsewhere {
        task_windows::in_main(cx, move |main, window, cx| {
            show_board(main, there, window, cx)
        });
    } else if !shell.hand_over(cx, move |main, window, cx| {
        show_board(main, there, window, cx)
    }) {
        shell.go(Route::Board, window, cx);
        shell.set_project(project, window, cx);
    }
}

/// Opens a task: the sheet closes with the screen it was over.
pub(super) fn show_task(
    shell: &mut Shell,
    task: &TaskId,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    if leave(shell, cx) {
        shell.open_task(task, window, cx);
    }
    cx.notify();
}

fn moves(shell: &Shell, shown: &Overview, cx: &mut Context<Shell>) -> Div {
    let here = shell.cockpit.selected.as_ref();
    let here = here.filter(|_| matches!(shell.route, Route::Thread | Route::Cockpit));
    let mut part = parts::part(parts::title(shown.moves_title()));
    for moves in &shown.moves {
        part = part.child(move_line(moves, here == Some(&moves.task), cx));
    }
    let more = (shown.more_moves > 0).then(|| {
        let text = trn("ui.sheet.waits.more", shown.more_moves);
        to_board("sheet-more-moves", text, cx)
    });
    let others = shown.others.clone();
    let others = others.map(|text| to_board("sheet-others", text.into(), cx));
    part.children(more).children(others)
}

fn move_line(moves: &Moves, here: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let task = moves.task.clone();
    let bar = moves.measure.as_ref().map(|measure| {
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(14.))
            .child(measure::bar(measure, false).w(px(120.)))
            .child(muted(measure.short.clone()))
    });
    let line = parts::line(false)
        .when(here, |s| s.border_color(c(theme::TEXT)))
        .child(
            div()
                .flex_none()
                .text_color(c(theme::RUNNING))
                .child(spinner(SharedString::from(format!("sheet-on-{task}")))),
        )
        .child(parts::words(moves.title.clone(), moves.text.clone()))
        .children(here.then(|| tag(tr("ui.sheet.moves.here"), TagKind::Info)))
        .children(bar)
        .id(SharedString::from(format!("sheet-move-{task}")))
        .cursor_pointer()
        .role(Role::Button)
        .aria_label(moves.title.clone())
        .hover(|s| s.bg(c(theme::SURFACE_SOFT)))
        .on_click(cx.listener(move |this, _, window, cx| show_task(this, &task, window, cx)));
    focusable(line)
}

/// A line that shows the tasks of the project on the Board.
fn to_board(id: &'static str, text: SharedString, cx: &mut Context<Shell>) -> Div {
    let link = div()
        .id(id)
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .py_1()
        .rounded(theme::radius_small())
        .cursor_pointer()
        .text_size(theme::text_secondary())
        .text_color(c(theme::TEXT_STRONG_MUTED))
        .role(Role::Link)
        .aria_label(text.clone())
        .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
        .child(text)
        .child(icon(AppIcon::ChevronRight, ICON_SMALL))
        .on_click(cx.listener(|this, _, window, cx| {
            let project = this.sheets.open.as_ref().map(|open| open.project.clone());
            if leave(this, cx) {
                show_board(this, project, window, cx);
            }
            cx.notify();
        }));
    div().flex().child(focusable(link))
}

/// Its repositories, its share of the week, its next work.
fn facts(open: &Open, cx: &mut Context<Shell>) -> Div {
    let Some(said) = open.said.overview.as_ref() else {
        return loading();
    };
    let fact = |label: &str| {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .gap_1()
            .min_w(px(220.))
            .p(px(14.))
            .rounded(theme::radius())
            .bg(c(theme::SURFACE_SOFT))
            .child(muted(tr(label)))
    };
    let mono = |text: String| div().font_family(theme::mono()).child(text);
    let repos = match said.repos.len() {
        0 => fact("ui.sheet.repo").child(tr("ui.sheet.repo.none")),
        n => {
            let label = if n == 1 {
                "ui.sheet.repo"
            } else {
                "ui.sheet.repos"
            };
            fact(label).children(said.repos.iter().map(|repo| {
                div()
                    .flex()
                    .flex_col()
                    .child(mono(repo.name.clone()).truncate())
                    .child(muted(repo_words(repo)).truncate())
            }))
        }
    };
    let week = fact("ui.sheet.week")
        .child(mono(week_words(said)))
        .child(muted(tr("ui.sheet.week.help")));
    let next = fact("ui.sheet.next");
    let next = match &said.next {
        Some(work) => next
            .child(div().truncate().child(work.title.clone()))
            .child(muted(scheduled_when(work.at))),
        None => next.child(tr("ui.sheet.next.none")).child(
            div().flex().child(
                low(button(
                    "sheet-plan",
                    tr("ui.sheet.next.plan"),
                    BtnKind::Secondary,
                ))
                .on_click(cx.listener(|this, _, _, cx| turn_to(this, Page::Planned, cx))),
            ),
        ),
    };
    div()
        .flex()
        .flex_wrap()
        .gap_3()
        .child(repos)
        .child(week)
        .child(next)
}
