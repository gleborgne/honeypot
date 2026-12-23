//! The mouse over the text of a terminal: it selects, opens a web link (Ctrl+click), or goes to
//! the program that asks for it (vim, htop…). Shift keeps it for the selection.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use honeypot_terminal::{Act, Button, Link, Mouse, Spot, Step};

use super::terminal_screen::{LINE, SIDE, TerminalScreen, cells};
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};

/// A link that the system could not open: the page says why.
pub(super) struct LinkFailed(pub(super) String);

impl EventEmitter<LinkFailed> for TerminalScreen {}

/// What the mouse is doing on the text.
#[derive(Default)]
pub(super) struct Pointer {
    /// Where it is, over the text.
    at: Option<Point<Pixels>>,
    /// The person selects.
    selecting: bool,
    /// The program that asked for the mouse has this button, last seen there.
    held: Option<Button>,
    told: Option<Spot>,
    /// The part of a line the wheel turned.
    turned: f32,
    pub(super) link: Option<Link>,
}

fn button_of(button: MouseButton) -> Option<Button> {
    match button {
        MouseButton::Left => Some(Button::Left),
        MouseButton::Middle => Some(Button::Middle),
        MouseButton::Right => Some(Button::Right),
        MouseButton::Navigate(_) => None,
    }
}

fn act(act: Act, held: Modifiers) -> Mouse {
    Mouse {
        act,
        alt: held.alt,
        ctrl: held.control,
    }
}

impl TerminalScreen {
    fn spot(&self, at: Point<Pixels>) -> Spot {
        let at = at - self.area.origin;
        let column = (at.x / self.cell).max(0.);
        Spot {
            row: (at.y / px(LINE)).max(0.) as usize,
            column: column as usize,
            right_half: column.fract() >= 0.5,
        }
    }

    /// The person types: what the pointer shows goes, until it moves.
    pub(super) fn forget_pointer(&mut self) {
        self.pointer.at = None;
    }

    /// The link under the pointer, read again at each drawing: the text moves under it.
    pub(super) fn look_under_pointer(&mut self) {
        let at = self.pointer.at.filter(|at| self.area.contains(at));
        self.pointer.link = at
            .zip(self.session.as_ref())
            .and_then(|(at, session)| session.link(self.spot(at)));
    }

    pub(super) fn mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus.focus(window, cx);
        window.prevent_default();
        let (spot, held) = (self.spot(event.position), event.modifiers);
        let (Some(session), Some(button)) = (&self.session, button_of(event.button)) else {
            return;
        };
        cx.notify();
        if button == Button::Left && held.secondary(cx) {
            let inside = self.area.contains(&event.position);
            if let Some(link) = session.link(spot).filter(|_| inside) {
                if let Err(error) = crate::opener::open_url(&link.url) {
                    cx.emit(LinkFailed(error));
                }
                return;
            }
        }
        if !held.shift && session.mouse(act(Act::Press(button), held), spot) {
            self.pointer.held = Some(button);
            self.pointer.told = Some(spot);
        } else if button == Button::Left {
            if held.shift && session.selected().is_some() {
                session.select_to(spot);
            } else {
                session.select(spot, event.click_count);
            }
            self.pointer.selecting = true;
        }
    }

    /// The pointer moves over the text, no button held.
    pub(super) fn hover(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if event.pressed_button.is_some() {
            return;
        }
        let spot = self.spot(event.position);
        let before = self.pointer.at.replace(event.position);
        if before.map(|at| cell_of(self.spot(at))) == Some(cell_of(spot)) {
            return;
        }
        if let Some(session) = self.session.as_ref().filter(|_| !event.modifiers.shift) {
            session.mouse(act(Act::Move(None), event.modifiers), spot);
        }
        cx.notify();
    }

    /// The pointer moves anywhere in the window.
    fn moved(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let pressed = event.pressed_button.and_then(button_of);
        let spot = self.spot(event.position);
        if !self.area.contains(&event.position) && self.pointer.at.take().is_some() {
            cx.notify();
        }
        let Some(session) = &self.session else {
            return;
        };
        if let Some(button) = self.pointer.held {
            if pressed != Some(button) {
                // Let go out of the window.
                self.let_button_go(event.position, event.modifiers);
            } else if self.pointer.told.map(cell_of) != Some(cell_of(spot)) {
                session.mouse(act(Act::Move(Some(button)), event.modifiers), spot);
                self.pointer.told = Some(spot);
            }
        } else if self.pointer.selecting {
            if pressed != Some(Button::Left) {
                self.pointer.selecting = false;
                return;
            }
            // Past an edge, the text follows.
            if event.position.y < self.area.top() {
                session.scroll(Step::Lines(1));
            } else if event.position.y > self.area.bottom() {
                session.scroll(Step::Lines(-1));
            }
            session.select_to(spot);
            cx.notify();
        }
    }

    fn released(&mut self, event: &MouseUpEvent) {
        let button = button_of(event.button);
        if button.is_some() && button == self.pointer.held {
            self.let_button_go(event.position, event.modifiers);
        }
        if button == Some(Button::Left) {
            self.pointer.selecting = false;
        }
    }

    fn let_button_go(&mut self, at: Point<Pixels>, held: Modifiers) {
        if let (Some(button), Some(session)) = (self.pointer.held.take(), &self.session) {
            session.mouse(act(Act::Release(button), held), self.spot(at));
        }
    }

    pub(super) fn turn(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        self.pointer.turned += event.delta.pixel_delta(px(LINE)).y / px(LINE);
        let lines = self.pointer.turned.trunc();
        self.pointer.turned -= lines;
        if let Some(session) = self.session.as_ref().filter(|_| lines != 0.) {
            session.wheel(lines as i32, self.spot(event.position));
            cx.notify();
        }
        cx.stop_propagation();
    }

    /// Where the link leads and how to open it, in the corner of the screen, as a browser does.
    pub(super) fn link_line(&self) -> Option<Div> {
        let link = self.pointer.link.as_ref()?;
        // Never over the link itself.
        let rows = f32::from(self.area.size.height) / LINE;
        let low = (link.parts.last()).is_some_and(|(row, ..)| *row as f32 + 4. > rows);
        Some(
            div()
                .absolute()
                // On the right: a line starts on the left, where it is read and written.
                .right(px(SIDE - 8.))
                .map(|d| if low { d.top(px(6.)) } else { d.bottom(px(6.)) })
                .max_w(relative(0.9))
                .flex()
                .gap_2()
                .px_2()
                .py_1()
                .bg(c(theme::SURFACE))
                .border_1()
                .border_color(c(theme::BORDER))
                .rounded(theme::radius_small())
                .text_size(px(theme::TEXT_META))
                // The address the program hides behind another text has to be read.
                .children(link.hidden.then(|| {
                    div()
                        .min_w_0()
                        .truncate()
                        .font_family(theme::MONO)
                        .child(link.url.clone())
                }))
                .child(
                    div()
                        .flex_none()
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(tr(if cfg!(target_os = "macos") {
                            "ui.terminal.link.mac"
                        } else {
                            "ui.terminal.link"
                        })),
                ),
        )
    }
}

fn cell_of(spot: Spot) -> (usize, usize) {
    (spot.row, spot.column)
}

/// Follows the pointer out of the text, until the button is let go.
pub(super) fn follow(entity: &Entity<TerminalScreen>, window: &mut Window) {
    let (moved, released) = (entity.clone(), entity.clone());
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
        if phase == DispatchPhase::Bubble {
            moved.update(cx, |this, cx| this.moved(event, cx));
        }
    });
    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
        if phase == DispatchPhase::Bubble {
            released.update(cx, |this, _| this.released(event));
        }
    });
}

/// The line under the link.
pub(super) fn paint_link(link: &Link, area: Bounds<Pixels>, cell: Pixels, window: &mut Window) {
    for (row, column, columns) in &link.parts {
        let mut line = cells(area.origin, cell, *row, *column, *columns);
        line.origin.y += px(LINE - 3.);
        line.size.height = px(1.);
        window.paint_quad(fill(line, c(theme::LINK)));
    }
}
