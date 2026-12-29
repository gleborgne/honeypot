//! The "/" menu over a message box: the commands of HoneyPot, then those of the harness that
//! reads the messages.
//!
//! The text keeps the focus: the arrows move in the menu, Enter or Tab takes the row, Esc closes
//! the menu. A command of the harness is written in the box; one of HoneyPot is done at once, or
//! lists its values. What fits is worked out by `viewmodel` and `own_commands` (unit-tested).

use std::sync::Arc;

use gpui_kit::component::input::{Enter, Escape, IndentInline, MoveDown, MoveUp, Position};
use gpui_kit::*;

use super::{Composer, WriteTo, suggestion};
use crate::app::Shell;
use crate::screens::catalog_kit::harness_label;
use crate::screens::chats;
use crate::screens::pickers::menu_box;
use crate::{conversation_commands, harness_models};
use honeypot_client::{ConversationRef, SlashCommand};
use honeypot_ui::components::{AppIcon, ICON, icon};
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::own_commands::{self, OwnCommand, Reach, Value};
use honeypot_view::viewmodel;

/// The menu of one message box.
#[derive(Default)]
pub struct SlashMenu {
    /// Whose commands these are, set when the human starts a command.
    reader: Option<ConversationRef>,
    /// What HoneyPot can do in it, read at the same time.
    reach: Reach,
    selected: usize,
    scroll: ScrollHandle,
}

impl SlashMenu {
    /// Stays closed until the human writes another command.
    pub fn close(&mut self) {
        *self = Self::default();
    }
}

#[derive(Clone)]
enum Row {
    Command(SlashCommand),
    Value(Value),
}

/// What the menu shows now.
struct Shown {
    rows: Vec<Row>,
    /// What is missing, or why there is nothing.
    note: Option<SharedString>,
}

enum Key {
    Up,
    Down,
    Choose,
    Close,
}

/// The text changed: opens the menu on a `/` that starts a word or on the values of a command of HoneyPot,
/// closes it when the name is over.
pub(super) fn text_changed(
    shell: &mut Shell,
    to: &WriteTo,
    window: &Window,
    cx: &mut Context<Shell>,
) {
    let Some(composer) = to.composer(shell) else {
        return;
    };
    let (text, caret) = written(composer, cx);
    let typed = viewmodel::slash_typed(&text, caret).map(|typed| typed.query);
    let command = own_commands::choosing(&text).map(|(command, _)| command);
    let filled = !text.is_empty();
    let changed = std::mem::replace(&mut composer.filled, filled) != filled;
    // The textarea paints edits itself. Only the suggestion and fold depend on emptiness.
    if composer.commands.reader.is_none() && typed != Some("") && command.is_none() {
        if changed
            && (composer.reply.text.is_some()
                || honeypot_view::message_box::needs_settle(
                    honeypot_ui::layout::viewport_height(window),
                    false,
                ))
        {
            cx.notify();
        }
        return;
    }
    let (reader, reach) = (to.reader(shell), to.reach(shell));
    let client = Arc::clone(&to.side(shell).client);
    let Some(composer) = to.composer(shell) else {
        return;
    };
    let menu = &mut composer.commands;
    match (typed, reader) {
        // Only the `/` opens it: once closed, the rest of the name does not bring it back.
        (Some(""), Some(reader)) => {
            conversation_commands::refresh(&reader, client, cx);
            menu.close();
            menu.reader = Some(reader);
            menu.reach = reach;
        }
        (Some(_), _) => {
            menu.selected = 0;
            menu.scroll.scroll_to_item(0);
        }
        (None, reader) => {
            menu.close();
            if command.is_some_and(|command| reach.can(command)) {
                open_values(menu, reader, reach, cx);
            }
        }
    }
    cx.notify();
}

/// The text of the box, and the place of the caret in it, in bytes.
fn written(composer: &Composer, cx: &App) -> (SharedString, usize) {
    let input = composer.input.read(cx);
    (input.value(), input.cursor())
}

/// Shows the values of the command written in the box.
fn open_values(
    menu: &mut SlashMenu,
    reader: Option<ConversationRef>,
    reach: Reach,
    cx: &mut Context<Shell>,
) {
    harness_models::refresh(&reach.harness, cx);
    menu.close();
    menu.reader = reader;
    menu.reach = reach;
}

/// `None`: the menu is closed.
fn shown(composer: &Composer, cx: &App) -> Option<Shown> {
    let state = &composer.commands;
    let reader = state.reader.as_ref()?;
    let (text, caret) = written(composer, cx);
    if let Some((command, query)) = own_commands::choosing(&text) {
        let (values, note) = value_choices(command, &state.reach, query);
        return Some(Shown {
            rows: values.into_iter().map(Row::Value).collect(),
            note,
        });
    }
    let typed = viewmodel::slash_typed(&text, caret)?;
    let query = typed.query;
    let known = conversation_commands::known(reader, cx);
    let theirs = known.list.as_deref().map_or(&[][..], Vec::as_slice);
    // Beside other words, HoneyPot does nothing itself: the message goes to the agent.
    let nothing = Reach::default();
    let reach = match typed.is_alone() {
        true => &state.reach,
        false => &nothing,
    };
    let all = own_commands::with_own(theirs, reach);
    let found = viewmodel::slash_matches(&all, query);
    let note = match &known.list {
        None if known.failed => Some("ui.commands.failed"),
        None => Some("ui.commands.loading"),
        Some(_) if all.is_empty() => Some("ui.commands.none"),
        // A path or a word that is no command: nothing to say after its first letters.
        Some(_) if found.is_empty() && query.contains('/') => return None,
        Some(_) => found.is_empty().then_some("ui.commands.no_match"),
    };
    Some(Shown {
        rows: found.into_iter().cloned().map(Row::Command).collect(),
        note: note.map(tr),
    })
}

/// The values of `/model` or `/effort`, with what is missing or why there is none. The model button
/// of an agent lists them too.
pub fn value_choices(
    command: OwnCommand,
    reach: &Reach,
    query: &str,
) -> (Vec<Value>, Option<SharedString>) {
    let known = harness_models::known(&reach.harness);
    let list = known.list.as_deref();
    let rows = own_commands::values(command, reach, list, query);
    let any = |query| !own_commands::values(command, reach, list, query).is_empty();
    let note = if !rows.is_empty() {
        None
    } else if any("") {
        Some(tr("ui.commands.own.no_value"))
    } else if command == OwnCommand::Effort {
        Some(tr("ui.catalog.effort.no_setting"))
    } else {
        let key = if known.loading {
            "ui.catalog.models.loading"
        } else {
            "ui.commands.own.no_models"
        };
        let harness = harness_label(&reach.harness).to_string();
        Some(trf(key, &[("harness", harness)]))
    };
    (rows, note)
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
    let Some(Shown { rows, .. }) = shown(composer, cx) else {
        return false;
    };
    let (text, caret) = written(composer, cx);
    let menu = &mut composer.commands;
    match key {
        Key::Close => menu.close(),
        // Nothing to choose: the message is sent as it is written.
        _ if rows.is_empty() => return false,
        Key::Up | Key::Down => {
            let down = matches!(key, Key::Down);
            menu.selected = viewmodel::slash_step(menu.selected, rows.len(), down);
            menu.scroll.scroll_to_item(menu.selected);
        }
        Key::Choose => {
            let row = rows[menu.selected.min(rows.len() - 1)].clone();
            // The whole name of a command of the harness is already there: Enter sends it.
            if let Row::Command(command) = &row
                && OwnCommand::of(&command.name).is_none()
                && viewmodel::slash_typed(&text, caret).is_some_and(|t| t.query == command.name)
            {
                menu.close();
                return false;
            }
            take(shell, to, row, window, cx);
        }
    }
    cx.notify();
    true
}

/// Does what a row says.
fn take(shell: &mut Shell, to: &WriteTo, row: Row, window: &mut Window, cx: &mut Context<Shell>) {
    match row {
        Row::Command(command) => match OwnCommand::of(&command.name) {
            Some(own) => start(shell, to, own, "", window, cx),
            None => {
                if let Some(composer) = to.composer(shell) {
                    composer.commands.close();
                    let (text, caret) = written(composer, cx);
                    if let Some(typed) = viewmodel::slash_typed(&text, caret) {
                        let (text, caret) = typed.with(&command);
                        write_at(composer, text, caret, window, cx);
                    }
                }
            }
        },
        Row::Value(value) => {
            let Some(conversation) = to.reader(shell) else {
                return;
            };
            if let Some(composer) = to.composer(shell) {
                composer.commands.close();
                write(composer, String::new(), window, cx);
            }
            let at = match to {
                WriteTo::Chat | WriteTo::Project => None,
                WriteTo::Run | WriteTo::Task(..) => shell.open_machine(),
            };
            shell.call_to(
                at,
                window,
                cx,
                move |client| client.change_settings(&conversation, &value.change),
                |_, _, _, _| {},
            );
        }
    }
}

/// Does the command of HoneyPot written in the box, instead of sending it to the agent. `false`:
/// this is a message.
pub(super) fn run_own(
    shell: &mut Shell,
    to: &WriteTo,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> bool {
    let Some(composer) = to.composer(shell) else {
        return false;
    };
    let text = composer.input.read(cx).value();
    let Some((command, rest)) = own_commands::written(&text) else {
        return false;
    };
    start(shell, to, command, rest, window, cx);
    true
}

/// `rest`: what is written after the name of the command.
fn start(
    shell: &mut Shell,
    to: &WriteTo,
    command: OwnCommand,
    rest: &str,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let (reader, reach) = (to.reader(shell), to.reach(shell));
    if !reach.can(command) {
        shell.store.error = Some(command.refusal().into());
        cx.notify();
        return;
    }
    if command == OwnCommand::Clear {
        chats::start_afresh(shell, rest.to_owned(), window, cx);
        return;
    }
    if let Some(composer) = to.composer(shell) {
        write(composer, format!("/{} {rest}", command.name()), window, cx);
        open_values(&mut composer.commands, reader, reach, cx);
        cx.notify();
    }
}

/// Puts `text` in the message box, the caret after it.
pub(super) fn write(
    composer: &mut Composer,
    text: String,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let end = text.len();
    write_at(composer, text, end, window, cx);
}

/// `caret`: in bytes.
fn write_at(
    composer: &mut Composer,
    text: String,
    caret: usize,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let line = text[..caret].matches('\n').count();
    let start = text[..caret].rfind('\n').map_or(0, |at| at + 1);
    let column = text[start..caret].chars().count();
    composer.input.update(cx, |input, cx| {
        input.set_value(text, window, cx);
        input.set_cursor_position(Position::new(line as u32, column as u32), window, cx);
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
            if press(shell, &tab, Key::Choose, window, cx)
                || suggestion::take(shell, &tab, window, cx)
            {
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
        .children(suggestion::ghost(composer, to, cx))
        .children(menu(composer, to, cx))
}

fn menu(composer: &Composer, to: &WriteTo, cx: &mut Context<Shell>) -> Option<Div> {
    let Shown { rows, note } = shown(composer, cx)?;
    let state = &composer.commands;
    let mut view = menu_box("slash-menu")
        .w(px(520.))
        .max_h(px(320.))
        .track_scroll(&state.scroll);
    let selected = state.selected.min(rows.len().saturating_sub(1));
    for (n, row) in rows.into_iter().enumerate() {
        view = view.child(row_view(row, n == selected, to, cx));
    }
    let view = view.children(note.map(|note| {
        div()
            .px_2()
            .py(px(7.))
            .text_size(theme::text_secondary())
            .text_color(c(theme::TEXT_SUBTLE))
            .child(note)
    }));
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

fn row_view(row: Row, selected: bool, to: &WriteTo, cx: &mut Context<Shell>) -> Stateful<Div> {
    let (id, name) = match &row {
        Row::Command(command) => (&command.name, format!("/{}", command.name)),
        Row::Value(value) => (&value.id, value.name.clone()),
    };
    let to = to.clone();
    let view = div()
        .id(SharedString::from(format!("slash-{id}")))
        .flex()
        .flex_none()
        .flex_col()
        .px_2()
        .py(px(6.))
        .rounded(theme::radius_small())
        .text_size(theme::text_secondary())
        .cursor_pointer()
        .role(Role::MenuItem)
        .aria_label(SharedString::from(name.clone()))
        .hover(|s| s.bg(c(theme::SURFACE_MUTED)));
    let view = match &row {
        Row::Command(command) => command_view(view, name, command),
        Row::Value(value) => view
            .flex_row()
            .items_center()
            .gap_2()
            .child(div().flex_1().min_w_0().truncate().child(name))
            .children(value.on.then(|| icon(AppIcon::Check, ICON))),
    };
    let view = view.on_click(cx.listener(move |shell, _, window, cx| {
        take(shell, &to, row.clone(), window, cx);
        cx.notify();
    }));
    if selected {
        view.bg(c(theme::SURFACE_MUTED))
    } else {
        view
    }
}

/// A command: its name and what to write after it, then what it does.
fn command_view(view: Stateful<Div>, name: String, command: &SlashCommand) -> Stateful<Div> {
    let summary = viewmodel::slash_summary(command).to_owned();
    view.child(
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
            .text_size(theme::text_meta())
            .text_color(c(theme::TEXT_SUBTLE))
            .child(summary)
    }))
}
