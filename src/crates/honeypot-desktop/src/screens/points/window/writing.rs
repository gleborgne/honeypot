//! The text of the small window: the editor of the tasks, and what is wrong with its words.

use std::rc::Rc;

use gpui_kit::*;

use super::NoteWindow;
use crate::screens::description;
use crate::screens::points::page::Room;
use honeypot_ui::theme::{self, c};
use honeypot_view::quick_note;

/// Rows of text before the window grows.
const ROWS: usize = 10;
/// Part of the screen the text may take: the window is as high as what it shows.
const TALLEST: f32 = 0.45;

impl NoteWindow {
    /// The field, and why the words were not taken.
    pub(super) fn words(
        &self,
        label: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let weak = cx.weak_entity();
        let on_paste = Rc::new(
            move |item: &ClipboardItem, window: &mut Window, app: &mut App| {
                let files = description::incoming(item);
                if files.is_empty() {
                    return false;
                }
                // After the paste action: the editor is still busy with it.
                let weak = weak.clone();
                window.defer(app, move |window, app| {
                    let _ = weak.update(app, |this: &mut Self, cx| {
                        this.field.receive(files, window, cx);
                        cx.notify();
                    });
                });
                true
            },
        );
        let screen = window.display(cx).map_or(800., |display| {
            f32::from(display.visible_bounds().size.height)
        });
        let room = Room {
            rows: ROWS,
            tallest: screen * TALLEST,
        };
        let editor = (self.field).page_alone("note-text", label, room, on_paste, window, cx);
        // The service does not answer: said here, the words stay.
        let silent = self.store.read_error.as_ref();
        let silent = silent.map(|problem| wrong(problem.text.clone()));
        let unsaved = self.unsaved && !self.field.is_empty(cx);
        let unsaved = unsaved.then(|| wrong(quick_note::words().unsaved));
        [editor, self.field.refusal(), unsaved, silent]
            .into_iter()
            .flatten()
            .map(IntoElement::into_any_element)
            .collect()
    }
}

fn wrong(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(theme::text_meta())
        .text_color(c(theme::DANGER))
        .child(text.into())
}
