//! The "/" menu over a message box: the commands of the harness that reads the messages.
//!
//! The text keeps the focus: the arrows move in the menu, Enter or Tab writes the command, Esc
//! closes the menu. Which commands fit is worked out by `viewmodel` (unit-tested).

use std::sync::Arc;

use gpui_kit::component::input::{Enter, Escape, IndentInline, MoveDown, MoveUp, Position};
use gpui_kit::*;

use super::{Composer, WriteTo};
use crate::app::Shell;
use crate::conversation_commands;
use crate::screens::pickers::menu_box;
use honeypot_client::{ConversationRef, SlashCommand};
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::viewmodel;

/// The menu of one message box.
#[derive(Default)]
pub struct SlashMenu {
    /// Whose commands these are, set when the human starts a command.
    reader: Option<ConversationRef>,
    selected: usize,
    scroll: ScrollHandle,
}

impl SlashMenu {
    /// Stays closed until the human writes another command.
    pub fn close(&mut self) {
        *self = Self::default();
    }
}

enum Key {
    Up,
    Down,
    Choose,
    Close,
}

/// The text changed: opens the menu on the first `/`, closes it when the name is over.
pub(super) fn text_changed(shell: &mut Shell, to: &WriteTo, cx: &mut Context<Shell>) {
    let reader = to.reader(shell);
    let client = Arc::clone(&shell.store.client);
    let Some(composer) = to.composer(shell) else {
        return;
    };
    let text = composer.input.read(cx).value();
    let menu = &mut composer.commands;
    match (viewmodel::slash_query(&text), reader) {
        // Only the `/` opens it: once closed, the rest of the name does not bring it back.
        (Some(""), Some(reader)) => {
            conversation_commands::refresh(&reader, client, cx);
            menu.close();
            menu.reader = Some(reader);
        }
        (Some(_), _) => {
            menu.selected = 0;
            menu.scroll.scroll_to_item(0);
        }
        (None, _) => menu.close(),
    }
    cx.notify();
}

/// The commands the menu shows now, with the name being written. `None`: the menu is closed.
fn shown(composer: &Composer, cx: &App) -> Option<(String, Vec<SlashCommand>)> {
    let reader = composer.commands.reader.as_ref()?;
    let text = composer.input.read(cx).value();
    let query = viewmodel::slash_query(&text)?;
    let list = conversation_commands::known(reader, cx)
        .list
        .unwrap_or_default();
    let found = viewmodel::slash_matches(&list, query);
    Some((query.to_owned(), found.into_iter().cloned().collect()))
}

/// Returns `false` when the key is for the text field.
fn press(
    shell: &mut Shell,
    to: &WriteTo,
    key: Key,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> bool {
    let Some(composer) = to.composer(shell) else {
        return false;
    };
    let Some((query, found)) = shown(composer, cx) else {
        return false;
    };
    let menu = &mut composer.commands;
    match key {
        Key::Close => menu.close(),
        // Nothing to choose: the message is sent as it is written.
        _ if found.is_empty() => return false,
        Key::Up | Key::Down => {
            let down = matches!(key, Key::Down);
            menu.selected = viewmodel::slash_step(menu.selected, found.len(), down);
            menu.scroll.scroll_to_item(menu.selected);
        }
        Key::Choose => {
            let command = &found[menu.selected.min(found.len() - 1)];
            // Its whole name is already there: Enter sends it.
            if command.name == query {
                menu.close();
                return false;
            }
            write(composer, command, window, cx);
        }
    }
    cx.notify();
    true
}

/// Writes the command in the message box, the caret after it.
fn write(
    composer: &mut Composer,
    command: &SlashCommand,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let text = viewmodel::slash_text(command);
    let end = Position::new(0, text.chars().count() as u32);
    composer.commands.close();
    composer.input.update(cx, |input, cx| {
        input.set_value(text, window, cx);
        input.set_cursor_position(end, window, cx);
    });
}

/// The text field with its menu above it.
pub(super) fn around(
    field: impl IntoElement,
    composer: &Composer,
    to: &WriteTo,
    cx: &mut Context<Shell>,
) -> Div {
    let (up, down, tab, enter, escape) =
        (to.clone(), to.clone(), to.clone(), to.clone(), to.clone());
    div()
        .relative()
        .min_w_0()
        .capture_action(cx.listener(move |shell, _: &MoveUp, window, cx| {
            if press(shell, &up, Key::Up, window, cx) {
                cx.stop_propagation();
            }
        }))
        .capture_action(cx.listener(move |shell, _: &MoveDown, window, cx| {
            if press(shell, &down, Key::Down, window, cx) {
                cx.stop_propagation();
            }
        }))
        .capture_action(cx.listener(move |shell, _: &IndentInline, window, cx| {
            if press(shell, &tab, Key::Choose, window, cx) {
                cx.stop_propagation();
            }
        }))
        .capture_action(cx.listener(move |shell, key: &Enter, window, cx| {
            if !key.shift && press(shell, &enter, Key::Choose, window, cx) {
                cx.stop_propagation();
            }
        }))
        .capture_action(cx.listener(move |shell, _: &Escape, window, cx| {
            if press(shell, &escape, Key::Close, window, cx) {
                cx.stop_propagation();
            }
        }))
        .child(field)
        .children(menu(composer, to, cx))
}

fn menu(composer: &Composer, to: &WriteTo, cx: &mut Context<Shell>) -> Option<Div> {
    let (query, found) = shown(composer, cx)?;
    let state = &composer.commands;
    let known = conversation_commands::known(state.reader.as_ref()?, cx);
    let mut view = menu_box("slash-menu")
        .w(px(520.))
        .max_h(px(320.))
        .track_scroll(&state.scroll);
    if found.is_empty() {
        let why = match &known.list {
            Some(list) if list.is_empty() => "ui.commands.none",
            Some(_) => "ui.commands.no_match",
            None if known.failed => "ui.commands.failed",
            None => "ui.commands.loading",
        };
        // A path or a word that is no command: nothing to say after its first letters.
        if known.list.is_some() && query.contains('/') {
            return None;
        }
        view = view.child(
            div()
                .px_2()
                .py(px(7.))
                .text_size(px(theme::TEXT_SECONDARY))
                .text_color(c(theme::TEXT_SUBTLE))
                .child(tr(why)),
        );
    }
    let selected = state.selected.min(found.len().saturating_sub(1));
    for (n, command) in found.into_iter().enumerate() {
        view = view.child(row(command, n == selected, to, cx));
    }
    let closed = to.clone();
    let view = view.on_mouse_down_out(cx.listener(move |shell, _, _, cx| {
        if let Some(composer) = closed.composer(shell) {
            composer.commands.close();
            cx.notify();
        }
    }));
    Some(
        div().absolute().left_0().top(px(-10.)).child(deferred(
            anchored()
                .anchor(Anchor::BottomLeft)
                .snap_to_window_with_margin(px(8.))
                .child(view),
        )),
    )
}

/// A command: its name and what to write after it, then what it does.
fn row(
    command: SlashCommand,
    selected: bool,
    to: &WriteTo,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let to = to.clone();
    let name = SharedString::from(format!("/{}", command.name));
    let summary = viewmodel::slash_summary(&command).to_owned();
    let view = div()
        .id(SharedString::from(format!("slash-{}", command.name)))
        .flex()
        .flex_none()
        .flex_col()
        .px_2()
        .py(px(6.))
        .rounded(theme::radius_small())
        .text_size(px(theme::TEXT_SECONDARY))
        .cursor_pointer()
        .role(Role::MenuItem)
        .aria_label(name.clone())
        .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
        .child(
            div()
                .flex()
                .min_w_0()
                .gap_2()
                .child(
                    div()
                        .flex_none()
                        .max_w_full()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(name),
                )
                .children(command.hint.clone().map(|hint| {
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(hint)
                })),
        )
        .children((!summary.is_empty()).then(|| {
            div()
                .min_w_0()
                .truncate()
                .text_size(px(theme::TEXT_META))
                .text_color(c(theme::TEXT_SUBTLE))
                .child(summary)
        }))
        .on_click(cx.listener(move |shell, _, window, cx| {
            if let Some(composer) = to.composer(shell) {
                write(composer, &command, window, cx);
                cx.notify();
            }
        }));
    if selected {
        view.bg(c(theme::SURFACE_MUTED))
    } else {
        view
    }
}
