//! The row of tabs of a pane: the home of the task first, then what the human opened.

use gpui_kit::*;

use super::file_editor::{close_tab, is_dirty};
use super::page_parts::told_agent;
use super::panes::{change, shows, tab_id};
use super::terminal;
use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Row, is_held_by_you};
use honeypot_view::tabs::Tab;
use honeypot_view::thread::{self as model, AgentState};

const HEIGHT: f32 = 45.;

pub(super) fn tab_bar(
    shell: &Shell,
    row: &Row,
    pane: usize,
    named: bool,
    cx: &mut Context<Shell>,
) -> Div {
    let tabs = shell.thread.tabs();
    let shown = &tabs.panes()[pane];
    let active = shown.active();
    // With several panes, only the one that gets the next tab has a dark mark.
    let mark = if tabs.focus() == pane {
        theme::TEXT
    } else {
        theme::PANE_LINE
    };
    let mut bar = div()
        .flex()
        .flex_none()
        .h(px(HEIGHT))
        .w_full()
        .bg(c(theme::BG));
    if pane == 0 {
        bar = bar.child(home_tab(row, named, *active == Tab::Home, mark, cx));
        if !shown.tabs.is_empty() {
            bar = bar.child(div().flex_none().w(px(2.)).h_full().bg(c(theme::PANE_LINE)));
        }
    }
    let mut list = div()
        .id(("tabs", pane))
        .flex()
        .flex_1()
        .min_w_0()
        .h_full()
        .overflow_x_scroll()
        .track_scroll(&shell.thread.bars[pane]);
    for tab in &shown.tabs {
        list = list.child(open_tab_view(shell, row, tab, tab == active, mark, cx));
    }
    // The line under the bar stops under the open tab only.
    list = list.child(
        div()
            .flex_1()
            .h_full()
            .border_b_1()
            .border_color(c(theme::BORDER)),
    );
    let split = tabs.can_split(pane).then(|| {
        square_button(
            ("split", pane),
            AppIcon::DiffSplit,
            vec![tr("ui.thread.tabs.split")],
            SquareKind::Ghost,
        )
        .size(px(36.))
        .on_click(cx.listener(move |this, _, _, cx| change(this, |tabs| tabs.split(pane), cx)))
    });
    let join = (pane > 0).then(|| {
        square_button(
            ("join", pane),
            AppIcon::PaneJoin,
            vec![tr("ui.thread.tabs.join")],
            SquareKind::Ghost,
        )
        .size(px(36.))
        .on_click(cx.listener(move |this, _, _, cx| change(this, |tabs| tabs.join(pane), cx)))
    });
    bar.child(list).child(
        div()
            .flex()
            .flex_none()
            .items_center()
            .h_full()
            .px(px(4.))
            .border_b_1()
            .border_color(c(theme::BORDER))
            .children(terminal::new_button(shell, pane, cx))
            .children(split)
            .children(join),
    )
}

/// A tab on screen joins its page: white, a line on top, none under it.
fn cell(id: SharedString, on: bool, mark: theme::Color) -> Stateful<Div> {
    let cell = focusable(
        div()
            .id(id)
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .h_full()
            .cursor_pointer()
            .role(Role::Tab)
            .aria_selected(on),
    );
    if on {
        cell.bg(c(theme::SURFACE))
            .border_t_2()
            .border_color(c(mark))
            .pb(px(2.))
    } else {
        cell.border_b_1()
            .border_color(c(theme::BORDER))
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
    }
}

fn home_tab(
    row: &Row,
    named: bool,
    on: bool,
    mark: theme::Color,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let tip = tr("ui.thread.tabs.home");
    let tab = cell("tab-home".into(), on, mark)
        .aria_label(tip.clone())
        .px(px(15.))
        .child(icon(AppIcon::Home, 18.))
        .children(named.then(|| {
            div()
                .max_w(px(200.))
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .child(row.task.title.clone())
        }))
        .on_click(shows(&Tab::Home, cx));
    with_tooltip(tab, tip)
}

/// The icon, the name and the state of what a tab shows.
fn face(shell: &Shell, row: &Row, tab: &Tab, cx: &App) -> (AppIcon, String, Option<theme::Color>) {
    match tab {
        Tab::Home => (AppIcon::Home, tr("ui.thread.tabs.home").into(), None),
        Tab::Points => (AppIcon::Points, tr("ui.points.tab").into(), None),
        Tab::Team => (AppIcon::Supervised, tr("ui.team.tab").into(), None),
        Tab::Agent(agent) => {
            let dot = match told_agent(shell, row, agent).map(|a| a.state) {
                Some(AgentState::Asks) if is_held_by_you(row) => Some(theme::ACCENT),
                Some(AgentState::Asks | AgentState::Asleep) => Some(theme::TEXT_SUBTLE),
                Some(AgentState::Working) => Some(theme::RUNNING),
                Some(AgentState::Failed) => Some(theme::DANGER),
                Some(AgentState::Queued | AgentState::Done | AgentState::Cut) | None => None,
            };
            let name = model::agent_title(&shell.thread.runs, agent);
            (AppIcon::Agent, name, dot)
        }
        Tab::Document(name) => {
            let title = shell
                .thread
                .documents
                .iter()
                .find(|d| d.name == *name)
                .map_or_else(|| name.clone(), |d| d.title.clone());
            let dot = is_dirty(shell, tab, cx).then_some(theme::WRITE);
            (AppIcon::FileRead, title, dot)
        }
        Tab::File { path, .. } => {
            let name = path.rsplit('/').next().unwrap_or(path);
            let dot = is_dirty(shell, tab, cx).then_some(theme::WRITE);
            (AppIcon::Ide, name.to_owned(), dot)
        }
        Tab::Terminal { .. } => {
            let (name, _, dot) = terminal::face(shell, tab, cx).unwrap_or_default();
            (AppIcon::Terminal, name, dot)
        }
    }
}

fn open_tab_view(
    shell: &Shell,
    row: &Row,
    tab: &Tab,
    on: bool,
    mark: theme::Color,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let (name_icon, name, dot) = face(shell, row, tab, cx);
    let (middle, cross) = (tab.clone(), tab.clone());
    let id = tab_id(tab);
    let label = div().min_w_0().truncate().child(name.clone());
    let view = cell(SharedString::from(format!("tab-{id}")), on, mark)
        .aria_label(name.clone())
        .max_w(px(230.))
        .pl(px(12.))
        .pr(px(6.))
        .child(icon(name_icon, ICON))
        .child(if on {
            label.font_weight(FontWeight::SEMIBOLD)
        } else {
            label
        })
        .children(dot.map(|color| status_dot(Some(color))))
        .on_click(shows(tab, cx));
    // The team of a task stays with it.
    if *tab == Tab::Team {
        return with_tooltip(view.pr(px(12.)), name.into());
    }
    let view = view
        .child(
            square_button(
                SharedString::from(format!("close-{id}")),
                AppIcon::Close,
                vec![tr("ui.thread.tabs.close")],
                SquareKind::Ghost,
            )
            .size(px(28.))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                close_tab(this, &cross, cx);
            })),
        )
        .on_mouse_down(
            MouseButton::Middle,
            cx.listener(move |this, _, _, cx| close_tab(this, &middle, cx)),
        );
    let tip = terminal::face(shell, tab, cx).map_or_else(|| name.into(), |(_, tip, _)| tip);
    with_tooltip(view, tip)
}
