//! The terminals of a task: opening one in a folder, its tab, and the question asked before
//! stopping a command. The shell stops with its tab, its task or the app.

use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use honeypot_core::TaskId;

use super::file_page::{page_head, place_line};
use super::open_tab;
use super::panes::change;
use super::terminal_mouse::LinkFailed;
use super::terminal_screen::{TerminalScreen, folder_of};
use super::terminal_search;
use crate::app::Shell;
use crate::screens::machine_notice;
use crate::screens::pickers::{Menu, below, menu_box, menu_title, toggle};
use crate::task_windows;
use honeypot_client::{PlaceKind, TaskPlace};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::tabs::{Tab, terminal_name};

const NEW_KEYS: &str = if cfg!(target_os = "macos") {
    "Cmd+T"
} else {
    "Ctrl+T"
};

static DEMO: AtomicBool = AtomicBool::new(false);

/// `--mock`: a terminal in a folder that does not exist opens in another one.
pub fn set_demo() {
    DEMO.store(true, Ordering::Relaxed);
}

pub(super) fn is_demo() -> bool {
    DEMO.load(Ordering::Relaxed)
}

/// What the human leaves while a command runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leave {
    Window,
    App,
    /// HoneyPot closes for its update.
    Update,
}

fn place_of<'a>(shell: &'a Shell, id: &str) -> Option<&'a TaskPlace> {
    shell.thread.places.iter().find(|p| p.id == id)
}

/// The icon of a folder: the terminal already there, else a new one.
pub(super) fn open_in(shell: &mut Shell, place: &str, folder: &str, cx: &mut Context<Shell>) {
    let tabs = shell.thread.tabs();
    let tab = tabs
        .terminal_in(place, folder)
        .unwrap_or_else(|| tabs.new_terminal(place, folder));
    open_tab(shell, tab, cx);
}

/// One more terminal: asks where when the task works in several places.
pub(super) fn open_new(shell: &mut Shell, cx: &mut Context<Shell>) {
    if let Some(away) = machine_notice::open_place(shell) {
        let name = away.name().to_owned();
        let text = trf("ui.machines.thread.terminal_there", &[("name", name)]);
        shell.store.error = Some(text.to_string().into());
        cx.notify();
        return;
    }
    match shell.thread.places.as_slice() {
        [] => {}
        [only] => {
            let tab = shell.thread.tabs().new_terminal(&only.id, "");
            open_tab(shell, tab, cx);
        }
        _ => toggle(shell, Menu::Terminal(shell.thread.tabs().focus()), cx),
    }
}

/// The button at the end of a row of tabs, with the menu of the places.
pub(super) fn new_button(shell: &Shell, pane: usize, cx: &mut Context<Shell>) -> Option<Div> {
    if shell.thread.places.is_empty() || machine_notice::open_place(shell).is_some() {
        return None;
    }
    let open = shell.open_menu == Some(Menu::Terminal(pane));
    let button = square_button(
        ("new-terminal", pane),
        AppIcon::Terminal,
        vec![trf("ui.terminal.new", &[("keys", NEW_KEYS.to_owned())])],
        SquareKind::Ghost,
    )
    .size(px(36.))
    .when(open, |b| b.bg(c(theme::SURFACE_MUTED)))
    // The click already gave the focus to this pane.
    .on_click(cx.listener(|this, _, _, cx| open_new(this, cx)));
    let menu = open.then(|| {
        let mut menu = menu_box("terminal-menu")
            .w(px(320.))
            .child(menu_title(tr("ui.terminal.in")));
        for place in &shell.thread.places {
            menu = menu.child(place_row(place, cx));
        }
        below(menu, true)
    });
    Some(div().relative().flex_none().child(button).children(menu))
}

fn place_row(place: &TaskPlace, cx: &mut Context<Shell>) -> Stateful<Div> {
    let id = place.id.clone();
    let sign = match place.kind {
        PlaceKind::Project => AppIcon::Folder,
        PlaceKind::Worktree => AppIcon::Branch,
    };
    focusable(
        div()
            .id(SharedString::from(format!("terminal-in-{id}")))
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .h(px(TALL))
            .px_3()
            .rounded(theme::radius_small())
            .cursor_pointer()
            .role(Role::MenuItem)
            .aria_label(place.name.clone())
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .child(icon_colored(sign, ICON_SMALL, theme::TEXT_SUBTLE))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_family(theme::mono())
                    .text_size(theme::text_secondary())
                    .child(place.name.clone()),
            ),
    )
    .on_click(cx.listener(move |this, _, _, cx| {
        this.open_menu = None;
        let tab = this.thread.tabs().new_terminal(&id, "");
        open_tab(this, tab, cx);
    }))
}

/// The name of the tab, its tooltip, and its dot.
pub(super) fn face(
    shell: &Shell,
    tab: &Tab,
    cx: &App,
) -> Option<(String, SharedString, Option<theme::Color>)> {
    let Tab::Terminal {
        place,
        folder,
        number,
    } = tab
    else {
        return None;
    };
    let place = place_of(shell, place).map_or(place.as_str(), |p| &p.name);
    let at = if folder.is_empty() {
        place.to_owned()
    } else {
        format!("{place}/{folder}")
    };
    let screen = shell.thread.page(tab).terminal.as_ref();
    let dot = screen.map(|s| s.read(cx)).and_then(|screen| {
        if screen.is_over() {
            Some(theme::PLACEHOLDER)
        } else {
            screen.is_running().then_some(theme::RUNNING)
        }
    });
    Some((
        terminal_name(place, folder, *number),
        trf("ui.terminal.tip", &[("where", at)]),
        dot,
    ))
}

/// The screen of the tab, made the first time.
fn screen_of(
    shell: &mut Shell,
    tab: &Tab,
    cx: &mut Context<Shell>,
) -> Option<Entity<TerminalScreen>> {
    let Tab::Terminal { place, folder, .. } = tab else {
        return None;
    };
    if let Some(screen) = &shell.thread.page(tab).terminal {
        return Some(screen.clone());
    }
    let folder = folder_of(&place_of(shell, place)?.path, folder);
    let screen = cx.new(|cx| TerminalScreen::new(folder, cx));
    cx.subscribe(&screen, |shell, _, LinkFailed(error), cx| {
        shell.store.error = Some(error.clone().into());
        cx.notify();
    })
    .detach();
    shell.thread.page_mut(tab).terminal = Some(screen.clone());
    Some(screen)
}

/// Ctrl+F.
pub(super) fn search(shell: &mut Shell, tab: &Tab, window: &mut Window, cx: &mut Context<Shell>) {
    if let Some(screen) = screen_of(shell, tab, cx) {
        screen.update(cx, |screen, cx| screen.open_search(window, cx));
    }
}

pub(super) fn render(shell: &mut Shell, tab: &Tab, cx: &mut Context<Shell>) -> Div {
    let page = div().flex().flex_col().flex_1().min_w_0().min_h_0();
    let Tab::Terminal { place, folder, .. } = tab else {
        return page;
    };
    let Some(screen) = screen_of(shell, tab, cx) else {
        return page;
    };
    let place = place_of(shell, place);
    let title = if folder.is_empty() {
        tr("ui.terminal.root")
    } else {
        folder.clone().into()
    };
    let tools = match terminal_search::bar(&screen, cx) {
        Some(bar) => vec![bar.min_w(px(420.)).into_any_element()],
        None => tools(place, folder, &screen, cx),
    };
    let state = screen.read(cx);
    let (asking, over, error) = (state.asking, state.is_over(), state.error());
    page.child(page_head(title, place.map(place_line), tools).gap_y_1())
        .children(asking.then(|| closing(tab, &screen, cx)))
        .child(screen.clone())
        .children(over.then(|| stopped(error, &screen, cx)))
}

fn tools(
    place: Option<&TaskPlace>,
    folder: &str,
    screen: &Entity<TerminalScreen>,
    cx: &mut Context<Shell>,
) -> Vec<AnyElement> {
    let running = screen.read(cx).is_running();
    let square = |id: &'static str, sign, label| {
        square_button(id, sign, vec![tr(label)], SquareKind::Outline)
    };
    let (stopped, cleared, searched) = (screen.clone(), screen.clone(), screen.clone());
    let mut buttons = div().flex().flex_none().gap_1p5();
    if running {
        buttons = buttons.child(
            square(
                "terminal-interrupt",
                AppIcon::StopTurn,
                "ui.terminal.interrupt",
            )
            .on_click(move |_, window, cx| {
                stopped.read(cx).interrupt();
                focus(&stopped, window, cx);
            }),
        );
    }
    buttons = buttons.child(
        square("terminal-search", AppIcon::Search, "ui.terminal.search").on_click(
            move |_, window, cx| {
                searched.update(cx, |screen, cx| screen.open_search(window, cx));
            },
        ),
    );
    buttons = buttons.child(
        square("terminal-clear", AppIcon::Erase, "ui.terminal.clear").on_click(
            move |_, window, cx| {
                cleared.update(cx, |screen, cx| screen.clear(cx));
                focus(&cleared, window, cx);
            },
        ),
    );
    if let Some(place) = place {
        let (dir, folder) = (place.path.clone(), folder.to_owned());
        buttons = buttons.child(
            square("terminal-outside", AppIcon::External, "ui.terminal.outside").on_click(
                cx.listener(move |this, _, _, cx| {
                    this.store.error = crate::opener::open_terminal_in(&dir, &folder)
                        .err()
                        .map(Into::into);
                    cx.notify();
                }),
            ),
        );
    }
    let state = running.then(|| {
        div()
            .flex()
            .items_center()
            .gap_1p5()
            .text_size(theme::text_secondary())
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .child(status_dot(Some(theme::RUNNING)))
            .child(tr("ui.terminal.running"))
            .into_any_element()
    });
    state
        .into_iter()
        .chain([buttons.into_any_element()])
        .collect()
}

fn focus(screen: &Entity<TerminalScreen>, window: &mut Window, cx: &mut App) {
    let handle = screen.read(cx).focus.clone();
    window.focus(&handle, cx);
}

/// Two lines and their buttons, in a soft strip.
fn strip(title: SharedString, text: SharedString, buttons: Div) -> Div {
    div()
        .flex()
        .flex_none()
        .flex_wrap()
        .items_center()
        .gap_4()
        .bg(c(theme::BG))
        .border_color(c(theme::BORDER))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(200.))
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                .child(div().text_color(c(theme::TEXT_STRONG_MUTED)).child(text)),
        )
        .child(buttons.flex().flex_none().gap_2())
}

/// "A command is still running here", before closing the tab.
fn closing(tab: &Tab, screen: &Entity<TerminalScreen>, cx: &mut Context<Shell>) -> Div {
    let (kept, closed) = (screen.clone(), tab.clone());
    strip(
        tr("ui.terminal.close.title"),
        tr("ui.terminal.close.body"),
        div()
            .child(
                tall(button(
                    "terminal-keep",
                    tr("ui.terminal.close.keep"),
                    BtnKind::Primary,
                ))
                .on_click(move |_, window, cx| {
                    kept.update(cx, |screen, cx| {
                        screen.asking = false;
                        cx.notify();
                    });
                    focus(&kept, window, cx);
                }),
            )
            .child(
                tall(button(
                    "terminal-stop",
                    tr("ui.terminal.close.stop"),
                    BtnKind::Danger,
                ))
                .on_click(cx.listener(move |this, _, _, cx| {
                    change(this, |tabs| tabs.close(&closed), cx);
                })),
            ),
    )
    .px(px(24.))
    .py(px(12.))
    .border_b_1()
}

/// Under the text of a shell that is over, or that did not start.
fn stopped(
    error: Option<SharedString>,
    screen: &Entity<TerminalScreen>,
    _: &mut Context<Shell>,
) -> Div {
    let (title, text) = match error {
        Some(error) => (tr("ui.terminal.failed"), error),
        None => (tr("ui.terminal.over.title"), tr("ui.terminal.over.body")),
    };
    let again = screen.clone();
    strip(
        title,
        text,
        div().child(
            tall(button(
                "terminal-again",
                tr("ui.terminal.again"),
                BtnKind::Primary,
            ))
            .on_click(move |_, window, cx| {
                again.update(cx, |screen, cx| screen.start_again(cx));
                focus(&again, window, cx);
            }),
        ),
    )
    .mx(px(24.))
    .mb(px(20.))
    .p_4()
    .border_1()
    .rounded(theme::radius())
}

/// Closes the tab; asks first when a command runs in it.
pub(super) fn close(shell: &mut Shell, tab: &Tab, cx: &mut Context<Shell>) {
    let screen = shell.thread.page(tab).terminal.clone();
    match screen.filter(|s| s.read(cx).runs_now()) {
        Some(screen) => {
            screen.update(cx, |screen, _| screen.asking = true);
            change(shell, |tabs| tabs.show(tab.clone()), cx);
        }
        None => change(shell, |tabs| tabs.close(tab), cx),
    }
}

/// Gives the keyboard to the terminal on screen when it comes, and when what covered it goes.
/// Takes it back when another tab or a dialog comes.
pub(super) fn hold_keyboard(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let tab = shell.thread.tabs().active().clone();
    let here = screen_of(shell, &tab, cx).map(|screen| screen.read(cx).focus.clone());
    let covered = crate::focus::overlay_open(shell, window, cx);
    let held = shell
        .thread
        .terminals()
        .map(|screen| screen.read(cx).focus.clone())
        .find(|focus| focus.is_focused(window));
    if covered {
        if held.is_some() {
            shell.take_focus(None, window, cx);
            // It gets the keyboard back when the dialog goes.
            shell.thread.shown = None;
        }
        return;
    }
    if here.is_none() {
        if held.is_some() {
            shell.take_focus(None, window, cx);
        }
        shell.thread.shown = Some(tab);
        return;
    }
    let comes = shell.thread.shown.as_ref() != Some(&tab);
    let free = shell.focus.is_focused(window) || held.is_some();
    if comes || free {
        shell.take_focus(here, window, cx);
    }
    shell.thread.shown = Some(tab);
}

/// The keys go to a terminal.
pub fn terminal_has_keyboard(shell: &Shell, window: &Window, cx: &App) -> bool {
    let mut screens = shell.thread.terminals();
    screens.any(|screen| screen.read(cx).focus.is_focused(window))
}

/// The task page goes away: the keys of the app work again.
pub fn let_go(shell: &mut Shell, window: &mut Window, cx: &mut App) {
    shell.thread.shown = None;
    shell.thread.tip.hide();
    if terminal_has_keyboard(shell, window, cx) {
        shell.take_focus(None, window, cx);
    }
}

/// A command runs in a terminal of this task.
pub fn runs_in(shell: &Shell, task: &TaskId, cx: &App) -> bool {
    let runs = |shell: &Shell| {
        let mut screens = shell.thread.terminals_of(task);
        screens.any(|(_, screen)| screen.read(cx).is_running())
    };
    runs(shell) || (task_windows::others(shell, cx).iter()).any(|(_, other)| runs(other.read(cx)))
}

/// Closes the terminals of a task whose folders go away, in every window. The answer waits until the folders are
/// free: call it away from the window thread.
pub fn stop_all(shell: &mut Shell, task: &TaskId, cx: &mut App) -> impl FnOnce() + Send + use<> {
    let mut waits = stop_here(shell, task, cx);
    for (_, other) in task_windows::others(shell, cx) {
        waits.extend(other.update(cx, |other, cx| {
            cx.notify();
            stop_here(other, task, cx)
        }));
    }
    move || waits.into_iter().for_each(|wait| wait())
}

type Wait = Box<dyn FnOnce() + Send>;

fn stop_here(shell: &mut Shell, task: &TaskId, cx: &mut App) -> Vec<Wait> {
    let open: Vec<_> = shell
        .thread
        .terminals_of(task)
        .map(|(tab, screen)| (tab.clone(), screen.clone()))
        .collect();
    let mut waits = Vec::new();
    for (tab, screen) in open {
        let wait = screen.update(cx, |screen, _| screen.stop());
        waits.extend(wait.map(|wait| Box::new(wait) as Wait));
        shell.thread.close_in(task, &tab);
    }
    waits
}

/// Whether the window may close, or the app quit, now. Else the question comes on screen.
pub fn may_leave(shell: &mut Shell, leave: Leave, cx: &mut Context<Shell>) -> bool {
    let runs = shell.thread.terminals().any(|s| s.read(cx).runs_now());
    if runs {
        shell.thread.quitting = Some(leave);
        cx.notify();
    }
    !runs
}

/// "A command is still running in a terminal", over the window.
pub fn quit_dialog(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let leave = shell.thread.quitting?;
    let stay = |this: &mut Shell, _: &ClickEvent, _: &mut Window, cx: &mut Context<Shell>| {
        this.thread.quitting = None;
        cx.notify();
    };
    let (body, go) = match leave {
        Leave::Window => ("ui.terminal.quit.window", "ui.terminal.quit.stop"),
        Leave::App => ("ui.terminal.quit.app", "ui.terminal.quit.stop_app"),
        Leave::Update => ("ui.terminal.quit.update", "ui.terminal.quit.go_on"),
    };
    let panel = modal_panel(520.)
        .child(dialog_title(
            tr("ui.terminal.quit.title"),
            dialog_close("terminal-quit-x", true).on_click(cx.listener(stay)),
        ))
        .child(div().child(tr(body)))
        .child(
            div()
                .flex()
                .flex_wrap()
                .justify_end()
                .gap_2()
                .child(
                    button("terminal-quit-go", tr(go), BtnKind::Danger).on_click(cx.listener(
                        move |this, _, window, cx| {
                            this.thread.quitting = None;
                            match leave {
                                Leave::Window => window.remove_window(),
                                Leave::App => {
                                    this.service.shutdown_managed();
                                    cx.quit();
                                }
                                Leave::Update => crate::screens::app_update::go(this, cx),
                            }
                        },
                    )),
                )
                .child(
                    button(
                        "terminal-quit-stay",
                        tr("ui.terminal.quit.stay"),
                        BtnKind::Primary,
                    )
                    .on_click(cx.listener(stay)),
                ),
        );
    Some(modal("terminal-quit", panel))
}

/// A terminal of the open task where a command runs, or no more: no shell is started.
#[cfg(test)]
pub fn pretend_command(shell: &mut Shell, runs: bool, cx: &mut Context<Shell>) {
    let tab = Tab::Terminal {
        place: "p".into(),
        folder: String::new(),
        number: 1,
    };
    let page = shell.thread.page_mut(&tab);
    let screen = page
        .terminal
        .get_or_insert_with(|| cx.new(|cx| TerminalScreen::new("nowhere".into(), cx)));
    screen.update(cx, |screen, _| screen.pretends = runs);
}

/// `--screen thread-terminal…` (mock).
pub(super) fn demo(shell: &mut Shell, name: &str, cx: &mut Context<Shell>) {
    open_in(shell, "w-lot-6", "src/sessions", cx);
    match name {
        "thread-terminal-menu" => shell.open_menu = Some(Menu::Terminal(0)),
        "thread-terminal-close" => {
            let tab = shell.thread.tabs().active().clone();
            if let Some(screen) = screen_of(shell, &tab, cx) {
                screen.update(cx, |screen, _| screen.asking = true);
            }
        }
        "thread-terminal-quit" => shell.thread.quitting = Some(Leave::App),
        _ => {}
    }
}
