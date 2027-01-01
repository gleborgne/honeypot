//! The tabs of the open task on screen, in one to four panes, and their keys.

use gpui_kit::*;

use super::new_agent;
use super::{
    agent, agent_search, document_page, file_editor, file_page, home, open_tab, reload, tab_bar,
    team_page, terminal, terminal_screen,
};
use crate::app::{Shell, primary};
use crate::screens::{agent_review, machine_notice};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::Row;
use honeypot_view::tabs::{Tab, Tabs};

actions!(thread, [CloseTab, NextTab, PreviousTab, Find, NewTerminal]);

/// Ctrl+W closes the tab, Ctrl+Tab goes round the tabs of the pane, Ctrl+F searches in the
/// conversation of an agent or the text of a terminal, Ctrl+T opens a terminal. A terminal keeps
/// Ctrl+W for its shell, and Ctrl+F for a program that takes its whole screen: with Shift, they
/// work everywhere.
pub(super) fn key_bindings() -> Vec<KeyBinding> {
    let ctx = Some("Thread");
    let mut keys = vec![
        KeyBinding::new(primary!("w"), CloseTab, ctx),
        KeyBinding::new(primary!("shift-w"), CloseTab, ctx),
        KeyBinding::new(primary!("t"), NewTerminal, ctx),
        KeyBinding::new(primary!("f"), Find, ctx),
        KeyBinding::new(primary!("shift-f"), Find, ctx),
        KeyBinding::new("ctrl-tab", NextTab, ctx),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, ctx),
    ];
    keys.extend(terminal_screen::key_bindings());
    keys
}

pub(super) fn on_keys(page: Div, cx: &mut Context<Shell>) -> Div {
    page.on_action(cx.listener(|this, _: &CloseTab, _, cx| {
        let tab = this.thread.tabs().active().clone();
        file_editor::close_tab(this, &tab, cx);
    }))
    .on_action(cx.listener(|this, _: &Find, window, cx| {
        let tab = this.thread.tabs().active().clone();
        match tab {
            Tab::Agent(_) => agent_search::open(this, &tab, window, cx),
            Tab::Terminal { .. } => terminal::search(this, &tab, window, cx),
            _ => {}
        }
    }))
    .on_action(cx.listener(|this, _: &NewTerminal, _, cx| terminal::open_new(this, cx)))
    .on_action(cx.listener(|this, _: &NextTab, _, cx| change(this, |tabs| tabs.step(1), cx)))
    .on_action(cx.listener(|this, _: &PreviousTab, _, cx| change(this, |tabs| tabs.step(-1), cx)))
}

/// Changes the tabs, then reads what the ones on screen show.
pub(super) fn change(shell: &mut Shell, change: impl FnOnce(&mut Tabs), cx: &mut Context<Shell>) {
    shell.thread.change_tabs(change);
    reload(shell);
    cx.notify();
}

/// Tells the tabs apart in the ids of the elements.
pub(super) fn tab_id(tab: &Tab) -> SharedString {
    match tab {
        Tab::Home => "page-home".into(),
        Tab::Team => "page-team".into(),
        Tab::NewAgent => "page-new-agent".into(),
        Tab::Agent(agent) => format!("page-agent-{}-{}", agent.execution, agent.agent).into(),
        Tab::Document(name) => format!("page-document-{name}").into(),
        Tab::File { place, path } => format!("page-file-{place}-{path}").into(),
        Tab::Terminal {
            place,
            folder,
            number,
        } => format!("page-terminal-{place}-{number}-{folder}").into(),
    }
}

/// `room`: the width for all the panes.
pub(super) fn panes(
    shell: &mut Shell,
    row: &Row,
    room: f32,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Div {
    let mut area = div()
        .flex()
        .flex_1()
        .min_w_0()
        .h_full()
        .bg(c(theme::SURFACE));
    let columns = shell.thread.tabs().columns();
    let width = room / columns.len().max(1) as f32;
    for (x, panes) in columns.into_iter().enumerate() {
        let mut column = div().flex().flex_col().flex_1().min_w_0().h_full();
        if x > 0 {
            column = column.border_l_1().border_color(c(theme::PANE_LINE));
        }
        for (y, pane) in panes.into_iter().enumerate() {
            let view = pane_view(shell, row, pane, width, window, cx);
            column = column.child(if y > 0 {
                view.border_t_1().border_color(c(theme::PANE_LINE))
            } else {
                view
            });
        }
        area = area.child(column);
    }
    area
}

fn pane_view(
    shell: &mut Shell,
    row: &Row,
    pane: usize,
    width: f32,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let tab = shell.thread.tabs().panes()[pane].active().clone();
    let bar = tab_bar::tab_bar(shell, row, pane, cx);
    let band = machine_notice::thread_band(shell, &row.task.id, cx);
    let page = match &tab {
        Tab::Home => home::render(shell, row, width, window, cx),
        Tab::Team => team_page::tab(shell, width, window, cx),
        Tab::Agent(agent) => agent::render(shell, row, agent, window, cx),
        Tab::NewAgent => new_agent::render(shell, row, window, cx),
        Tab::Document(name) => document_page::document(shell, row, name, width, window, cx),
        Tab::File { place, path } => {
            file_editor::follow(shell, &tab, window, cx);
            file_page::render(shell, &tab, place, path, cx)
        }
        Tab::Terminal { .. } => terminal::render(shell, &tab, cx).into_any_element(),
    };
    // On the first tab, the review and the conversation take the place of each other.
    let home = (tab == Tab::Home).then(|| {
        let talk = agent_review::shows_talk(shell, &row.task.id);
        (talk, shell.thread.summary_compact)
    });
    let content = div()
        .id(tab_id(&tab))
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .child(page);
    let shows = (&row.task.id, &tab, home);
    let veils = &shell.veils;
    let content = veils.turning(("pane-shows", pane), shows, theme::SURFACE, content);
    div()
        .id(("pane", pane))
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .min_h_0()
        // Before the click does its work: what it opens comes in this pane.
        .capture_any_mouse_down(cx.listener(move |this, _, _, cx| {
            if this.thread.tabs().focus() != pane {
                this.thread.change_tabs(|tabs| tabs.set_focus(pane));
                cx.notify();
            }
        }))
        .child(bar)
        .children(band)
        .child(content)
}

/// A click that shows `tab`.
pub(super) fn shows(
    tab: &Tab,
    cx: &mut Context<Shell>,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let tab = tab.clone();
    cx.listener(move |this: &mut Shell, _: &ClickEvent, _, cx| open_tab(this, tab.clone(), cx))
}
