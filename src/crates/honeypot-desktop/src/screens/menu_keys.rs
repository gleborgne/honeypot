//! The keyboard in a menu without a search. A menu is drawn last, so Tab from its button would go
//! through the whole page first: the menu takes the keyboard, and its button has it back.

use gpui_kit::*;

use crate::app::{CloseDialog, Shell};

/// Where the keyboard goes when a menu opens, moves and closes.
#[derive(Clone)]
pub struct MenuFocus {
    list: FocusHandle,
    /// The line that has the keyboard at the opening.
    pub first: FocusHandle,
    pub button: FocusHandle,
}

impl MenuFocus {
    pub fn new(cx: &App) -> Self {
        let stop = || cx.focus_handle().tab_index(0).tab_stop(true);
        Self {
            list: cx.focus_handle(),
            first: stop(),
            button: stop(),
        }
    }

    /// Arrows go from line to line, Escape gives the keyboard back to the button.
    pub fn list(&self, list: Stateful<Div>, cx: &Context<Shell>) -> Stateful<Div> {
        let lines = self.list.clone();
        let button = self.button.clone();
        let list = list.track_focus(&lines);
        list.on_key_down(cx.listener(move |_, event: &KeyDownEvent, window, cx| {
            let before = window.focused(cx);
            match event.keystroke.key.as_str() {
                "down" => window.focus_next(cx),
                "up" => window.focus_prev(cx),
                _ => return,
            }
            // The first and the last line are the ends: the keyboard stays in the menu.
            if let Some(before) = before.filter(|_| !lines.contains_focused(window, cx)) {
                window.focus(&before, cx);
            }
            cx.stop_propagation();
        }))
        .on_action(cx.listener(move |shell, _: &CloseDialog, window, cx| {
            shell.close_top_dialog(cx);
            window.focus(&button, cx);
            cx.notify();
        }))
    }

    /// The line `n` of a menu whose keyboard starts on the line `start`.
    pub fn row(&self, n: usize, start: usize, row: Stateful<Div>) -> Stateful<Div> {
        if n == start {
            row.track_focus(&self.first)
        } else {
            row
        }
    }
}
