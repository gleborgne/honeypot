//! The message box of a low window, folded to one line while nobody writes in it.
//! `honeypot_view::message_box` decides; this module tells it what happens in the box. The text
//! field is the same one in both shapes: it takes the first key typed.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::*;

use super::{Composer, WriteTo};
use crate::app::Shell;
use crate::screens::cockpit;
use crate::screens::pickers::Menu;
use honeypot_ui::layout::viewport_height;
use honeypot_view::message_box::{Moment, folds, needs_settle};

/// Closer than this to the end of a conversation, the human reads its last words.
const AT_END: f32 = 2.;

pub(super) struct Fold {
    folded: bool,
    /// Around the field and the buttons of the box.
    area: FocusHandle,
    pressed: Rc<Cell<bool>>,
}

impl Fold {
    pub(super) fn new(cx: &mut App) -> Self {
        Self {
            folded: false,
            area: cx.focus_handle(),
            pressed: Rc::default(),
        }
    }
}

impl Composer {
    /// The box is one line.
    pub fn folded(&self) -> bool {
        self.fold.folded
    }

    fn has_keyboard(&self, window: &Window, cx: &App) -> bool {
        // What just took it may not be drawn yet: then only the field itself knows.
        self.input.focus_handle(cx).is_focused(window)
            || self.fold.area.contains_focused(window, cx)
    }

    /// The whole box, folded or not: knows when the keyboard is in it, and when the mouse is down.
    pub fn boxed(&self, content: Div, cx: &mut Context<Shell>) -> Div {
        let (pressed, shell) = (self.fold.pressed.clone(), cx.weak_entity());
        let area = self.fold.area.clone();
        let watch = canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let down = pressed.clone();
                window.on_mouse_event(move |_: &MouseDownEvent, phase, _, _| {
                    if phase.capture() {
                        down.set(true);
                    }
                });
                let release = move |window: &Window, cx: &mut App| {
                    if pressed.replace(false)
                        && needs_settle(viewport_height(window), area.is_focused(window))
                    {
                        let _ = shell.update(cx, |_, cx| cx.notify());
                    }
                };
                let up = release.clone();
                window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
                    if phase.capture() {
                        up(window, cx);
                    }
                });
                // Released where the window could not see it.
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase.capture() && event.pressed_button.is_none() {
                        release(window, cx);
                    }
                });
            },
        );
        content
            .relative()
            .track_focus(&self.fold.area)
            .child(watch.absolute().size_0())
    }
}

/// Folds or opens the message box for this draw. `scroll`: the conversation over it. Its first
/// line stays where it is; read to its end, it stays at its end.
pub fn settle(
    shell: &mut Shell,
    to: &WriteTo,
    scroll: Option<&ScrollHandle>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    super::suggestion::follow(shell, to, window, cx);
    let error = shell.store.error.is_some();
    let menu = shell.open_menu;
    let picks_reader = matches!(to, WriteTo::Run) && cockpit::picks_reader(shell);
    let Some(composer) = to.composer(shell) else {
        return;
    };
    let field = composer.input.entity_id();
    let menu =
        matches!(menu, Some(Menu::Rights(id) | Menu::Model(id) | Menu::Account(id)) if id == field);
    if composer.fold.area.is_focused(window) {
        // A click between the buttons: the human wants to write.
        composer
            .input
            .update(cx, |input, cx| input.focus(window, cx));
    }
    let filled = !composer.input.read(cx).value().is_empty() || !composer.images.is_empty();
    let now = Moment {
        window_height: viewport_height(window),
        holds: filled || menu || picks_reader || error,
        focused: composer.has_keyboard(window, cx),
        pressed: composer.fold.pressed.get(),
    };
    let folded = folds(composer.fold.folded, now);
    if std::mem::replace(&mut composer.fold.folded, folded) == folded {
        return;
    }
    if let Some(scroll) = scroll {
        let left = f32::from(scroll.max_offset().y) + f32::from(scroll.offset().y);
        if left < AT_END {
            scroll.scroll_to_bottom();
        }
    }
}
