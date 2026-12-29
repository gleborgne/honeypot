//! A point written as a page, in the editor of the tasks: formatting buttons, and each picture under
//! its link. [`Field`] holds the text and what is sent.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::input::InputEvent;
use gpui_kit::*;
use honeypot_core::{ProjectId, TaskId};

use super::field::{Act, Field, Hold, Words};
use crate::app::Shell;
use crate::screens::description::{self, Incoming};
use honeypot_ui::layout::viewport_height;
use honeypot_ui::markdown_box::{BoxView, MarkdownBox, OnPaste, Pictures};
use honeypot_ui::theme::{self, c};

/// Height of a row of the editor.
const ROW: f32 = 24.;

/// The pictures added to a page, by file name.
#[derive(Clone, Default)]
pub(super) struct Drawn(Rc<RefCell<Pictures>>);

impl Drawn {
    /// Draws it at once, or once it is read from the disk.
    pub fn add(&self, name: &str, file: &Incoming, page: &MarkdownBox, cx: &mut App) {
        if let Some(image) = file.preview_image() {
            self.0.borrow_mut().insert(name.to_owned(), image);
            return;
        }
        let (name, file) = (name.to_owned(), file.clone());
        let reading = cx.background_executor().spawn(async move { file.read() });
        let (drawn, editor) = (Rc::clone(&self.0), page.editor().downgrade());
        cx.spawn(async move |cx| {
            // Sending it says why it cannot be read.
            let Ok(ready) = reading.await else {
                return;
            };
            let format = ImageFormat::from_mime_type(&ready.media_type);
            let format = format.unwrap_or(ImageFormat::Png);
            let image = Arc::new(Image::from_bytes(format, ready.bytes));
            drawn.borrow_mut().insert(name, image);
            let _ = editor.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    pub fn rename(&self, old: &str, new: &str) {
        let mut drawn = self.0.borrow_mut();
        if let Some(image) = drawn.remove(old) {
            drawn.insert(new.to_owned(), image);
        }
    }

    fn has(&self, name: &str) -> bool {
        self.0.borrow().contains_key(name)
    }

    fn all(&self) -> Pictures {
        self.0.borrow().clone()
    }
}

/// How much room a page takes.
#[derive(Clone, Copy)]
pub struct Room {
    pub rows: usize,
    /// Height the text stops growing at.
    pub tallest: f32,
}

impl Room {
    /// In a dialog of the window, with `around` taken by what is not the text.
    pub fn within(window: &Window, rows: usize, around: f32) -> Self {
        let tallest = (viewport_height(window) - around).max(4. * ROW);
        Self {
            rows: rows.min((tallest / ROW) as usize),
            tallest,
        }
    }
}

impl Field {
    /// A page of Markdown. Enter goes to the next line; Ctrl+Enter calls `save`.
    pub fn page<V: 'static>(
        text: &str,
        placeholder: &str,
        save: Act<V>,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Self {
        let page = MarkdownBox::new(placeholder.to_owned().into(), window, cx);
        page.set_value(text.to_owned(), window, cx);
        cx.subscribe_in(
            page.editor(),
            window,
            move |view: &mut V, _, event: &InputEvent, window, cx| {
                // Changes already redraw the editor's ancestors, including the save button.
                if matches!(
                    event,
                    InputEvent::PressEnter {
                        secondary: true,
                        ..
                    }
                ) {
                    save(view, window, cx);
                }
            },
        )
        .detach();
        Self::of_page(page)
    }

    /// The editor, for a view that is not the shell: no button to pick a file or to dictate.
    pub fn page_alone(
        &self,
        id: &'static str,
        label: &str,
        room: Room,
        on_paste: OnPaste,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Div> {
        let Words::Page(page) = &self.input else {
            return None;
        };
        let view = BoxView {
            id,
            label: label.to_owned().into(),
            pictures: self.drawn.all(),
            on_paste,
            tools: Vec::new(),
            voice: div().into_any_element(),
            toggle: true,
            framed: true,
            rows: room.rows,
            tallest: Some(room.tallest),
            // They would open over the app, which may be hidden.
            enlarges: false,
            busy: self.is_sending(),
        };
        Some(page.clone().view(view, window, cx))
    }

    /// The editor with its buttons, and why the words were not taken. `place`: whose pictures
    /// those already there are.
    #[expect(clippy::too_many_arguments, reason = "what one editor needs")]
    pub fn page_view(
        &self,
        shell: &Shell,
        ids: PageIds,
        label: &str,
        place: Option<(&ProjectId, &TaskId)>,
        room: Room,
        hold: Hold,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) -> Option<Div> {
        let Words::Page(page) = &self.input else {
            return None;
        };
        let mut pictures = place.map_or_else(HashMap::new, |(project, task)| {
            // The service does not have those added here until the text is saved: asked too
            // early, it says that they do not exist.
            let here = |file: &str| self.drawn.has(file) || self.adds(file);
            description::page_pictures_but(shell, project, task, page, here, cx)
        });
        pictures.extend(self.drawn.all());
        let receive = hold.receive;
        let view = BoxView {
            id: ids.editor,
            label: label.to_owned().into(),
            pictures,
            on_paste: description::on_paste(receive, cx),
            tools: description::tools(ids.attach, receive, cx),
            voice: self.microphone(ids.dictate, cx).into_any_element(),
            toggle: true,
            framed: true,
            rows: room.rows,
            tallest: Some(room.tallest),
            enlarges: true,
            busy: self.is_sending(),
        };
        let editor = page.clone().view(view, window, cx);
        let editor = div()
            .w_full()
            .min_w_0()
            .drag_over::<ExternalPaths>(|style, _, _, _| style.bg(c(theme::SURFACE_SOFT)))
            .on_drop(
                cx.listener(move |shell, paths: &ExternalPaths, window, cx| {
                    cx.stop_propagation();
                    description::take_drop(shell, paths, receive, window, cx);
                }),
            )
            .child(editor);
        let view = div().flex().flex_col().gap_2().w_full().min_w_0();
        Some(view.child(editor).children(self.refusal()))
    }
}

/// The names of the parts of an editor.
#[derive(Clone, Copy)]
pub struct PageIds {
    pub editor: &'static str,
    pub attach: &'static str,
    pub dictate: &'static str,
}
