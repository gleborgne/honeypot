//! The preview of a task on the Board: which one shows, and the cards that open it. The pointer
//! rests on a card, or Space is pressed on it; Enter and a click open the task itself. The rules
//! are `honeypot_view::board_preview`; `floating` and `pinned` draw it.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use honeypot_core::TaskId;

use super::Drawn;
use crate::app::{Route, Shell};
use crate::focus::overlay_open;
use crate::screens::row_actions;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Group, Row};
use honeypot_view::board_preview::{BoardPreview, CLOSE_AFTER, OPEN_AFTER};
use honeypot_view::hover_card::{Spot, Timer};
use honeypot_view::preview_place::Rect;

actions!(board, [EnterPreview, LeavePreview]);

/// The card whose preview floats.
const CARD: &str = "BoardPreviewed";
/// That preview.
const PREVIEW: &str = "BoardPreview";

/// Tab goes from the card to its preview, and Shift-Tab back: on the page they are far apart.
pub fn key_bindings() -> [KeyBinding; 2] {
    [
        KeyBinding::new("tab", EnterPreview, Some(CARD)),
        KeyBinding::new("shift-tab", LeavePreview, Some(PREVIEW)),
    ]
}

/// Where the cards are, known once the page is laid out.
#[derive(Default)]
pub(super) struct Spots {
    /// The card whose preview floats.
    pub card: Option<Rect>,
    /// The other ones that wait for the human.
    pub avoid: Vec<Rect>,
}

pub(super) struct PreviewState {
    model: BoardPreview,
    pub reading: super::reading::Reading,
    /// Dropped, it no longer opens nor closes anything.
    timer: Option<Task<()>>,
    /// The card that takes the keyboard back when its preview closes.
    pub on_card: Option<TaskId>,
    pub card_focus: FocusHandle,
    /// The line of the list under the pointer: it shows its buttons.
    pub hovered: Option<TaskId>,
    pub anchor_x: f32,
    /// The preview that floats, and its first button.
    pub area: FocusHandle,
    pub inside: FocusHandle,
    /// The button that lets go of the one on the right.
    pub unpin_focus: FocusHandle,
    pub spots: Rc<RefCell<Spots>>,
    pub scroll: ScrollHandle,
    pub pinned_scroll: ScrollHandle,
}

impl PreviewState {
    pub fn new(cx: &mut Context<Shell>) -> Self {
        let stop = |cx: &mut Context<Shell>| cx.focus_handle().tab_index(0).tab_stop(true);
        Self {
            model: BoardPreview::default(),
            reading: Default::default(),
            timer: None,
            on_card: None,
            card_focus: stop(cx),
            hovered: None,
            anchor_x: 0.,
            area: cx.focus_handle(),
            inside: stop(cx),
            unpin_focus: stop(cx),
            spots: Rc::default(),
            scroll: ScrollHandle::default(),
            pinned_scroll: ScrollHandle::default(),
        }
    }

    pub fn floating(&self) -> Option<&TaskId> {
        self.model.floating()
    }

    pub fn is_by_key(&self) -> bool {
        self.model.is_by_key()
    }

    pub fn pinned(&self) -> Option<&TaskId> {
        self.model.pinned()
    }

    /// The arrows of the list go to this task; a preview opened by a key goes with them.
    pub fn choose(&mut self, task: TaskId) {
        self.timer = None;
        if self.model.is_by_key() && self.model.floating() != Some(&task) {
            self.model.toggle(task.clone());
        } else if !self.model.is_by_key() {
            self.model.hide();
        }
        self.on_card = Some(task);
    }

    /// Returns whether one was floating.
    pub fn hide(&mut self) -> bool {
        self.timer = None;
        self.model.hide()
    }

    /// The pointer does something else. One opened by a key stays.
    pub fn hide_from_pointer(&mut self) -> bool {
        self.timer = None;
        !self.model.is_by_key() && self.model.hide()
    }

    pub fn escape(&mut self, sees_pinned: bool) -> bool {
        self.timer = None;
        if let Some(task) = self.floating().or(self.pinned()).cloned()
            && self.reading.back(&task)
        {
            return true;
        }
        let pinned = self.pinned().cloned();
        let closed = self.model.escape(sees_pinned);
        // The one on the right gives the keyboard back to its own card.
        if pinned.is_some() && self.pinned().is_none() {
            self.on_card = pinned;
        }
        closed
    }

    pub fn retain(&mut self, exists: impl Fn(&TaskId) -> bool) {
        self.model.retain(exists);
    }

    /// Before the Board is drawn: the keyboard is never left in a preview that closed, and one
    /// opened by a key closes when the keyboard goes elsewhere.
    pub fn prepare(&mut self, window: &mut Window, cx: &mut App) {
        *self.spots.borrow_mut() = Spots::default();
        self.reading
            .retain(self.model.floating(), self.model.pinned());
        let within = self.area.contains_focused(window, cx);
        if self.model.is_by_key() && !within && !self.card_focus.contains_focused(window, cx) {
            self.model.hide();
        }
        let left = within && self.floating().is_none()
            || self.unpin_focus.is_focused(window) && self.pinned().is_none();
        if left {
            self.card_focus.focus(window, cx);
        }
    }
}

/// The pointer comes on a card or on its preview, or leaves it.
pub(super) fn moved(
    shell: &mut Shell,
    task: &TaskId,
    spot: Spot,
    on: bool,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let state = &mut shell.board.preview;
    if spot == Spot::Item {
        if on {
            state.hovered = Some(task.clone());
        } else {
            state.hovered.take_if(|over| over == task);
        }
        if shell.board.list {
            cx.notify();
        }
    }
    let state = &mut shell.board.preview;
    let timer = if on {
        state.model.enter(task.clone(), spot)
    } else {
        state.model.leave(task, spot)
    };
    let (after, open) = match timer {
        Timer::Keep => return,
        Timer::Stop => {
            state.timer = None;
            return;
        }
        Timer::Open => (OPEN_AFTER, Some(task.clone())),
        Timer::Close => (CLOSE_AFTER, None),
    };
    state.timer = Some(cx.spawn_in(window, async move |this, cx| {
        cx.background_executor().timer(after).await;
        while open.is_none()
            && let Ok(true) = this.update(cx, |shell, _| row_actions::is_snoozing(shell))
        {
            cx.background_executor().timer(after).await;
        }
        let _ = this.update_in(cx, |shell, window, cx| {
            let busy = shell.route != Route::Board || overlay_open(shell, window, cx);
            let model = &mut shell.board.preview.model;
            match open {
                Some(task) if !busy => {
                    model.open(task.clone());
                    shell.board.preview.anchor_x = window.mouse_position().x.into();
                    // The pointer does not move the keyboard from one card to another.
                    let state = &mut shell.board.preview;
                    if !state.card_focus.contains_focused(window, cx) {
                        state.on_card = Some(task);
                    }
                }
                Some(_) => return,
                None => {
                    model.hide();
                }
            }
            cx.notify();
        });
    }));
}

/// Space on a card.
pub(super) fn toggle(
    shell: &mut Shell,
    task: &TaskId,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let state = &mut shell.board.preview;
    state.timer = None;
    state.on_card = Some(task.clone());
    state.card_focus.focus(window, cx);
    // Already told on the right.
    if state.pinned() != Some(task) || !honeypot_view::board_layout::can_pin(shell.board.width) {
        state.model.toggle(task.clone());
    }
    cx.notify();
}

pub(super) fn pin(shell: &mut Shell, task: &TaskId, window: &mut Window, cx: &mut Context<Shell>) {
    let state = &mut shell.board.preview;
    state.timer = None;
    let by_key = state.area.contains_focused(window, cx);
    state.model.pin(task.clone());
    state.on_card = Some(task.clone());
    state.pinned_scroll.set_offset(Point::default());
    if by_key {
        state.unpin_focus.focus(window, cx);
    }
    cx.notify();
}

pub(super) fn unpin(shell: &mut Shell, cx: &mut Context<Shell>) {
    let state = &mut shell.board.preview;
    state.on_card = state.pinned().cloned();
    state.model.unpin();
    cx.notify();
}

/// A card of the Board: it opens its task, and its preview.
pub(super) fn previewed(
    card: Stateful<Div>,
    drawn: &Drawn,
    row: &Row,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let id = row.task.id.clone();
    let shell = drawn.shell;
    let state = &shell.board.preview;
    let shown = state.floating() == Some(&id);
    let yours = row.group == Group::YourTurn;
    let spots = state.spots.clone();
    let record = canvas(
        move |bounds, _, _| {
            let mut spots = spots.borrow_mut();
            if shown {
                spots.card = Some(rect_of(bounds));
            } else if yours {
                spots.avoid.push(rect_of(bounds));
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0();
    let handle = if state.on_card.as_ref() == Some(&id) {
        Some(&state.card_focus)
    } else {
        // After a pass through the requests, the keyboard comes back to its card.
        let back = yours && shell.queue.back_on.as_ref() == Some(&id);
        back.then_some(&shell.queue.back_focus)
    };
    let (over, pressed) = (id.clone(), id.clone());
    card.relative()
        .when_some(handle, |card, handle| card.track_focus(handle))
        .when(shown, |card| {
            card.border_color(c(theme::TEXT))
                .key_context(CARD)
                .on_action(cx.listener(|this, _: &EnterPreview, window, cx| {
                    let inside = this.board.preview.inside.clone();
                    window.focus(&inside, cx);
                    cx.notify();
                }))
        })
        .on_hover(cx.listener(move |this, on: &bool, window, cx| {
            moved(this, &over, Spot::Item, *on, window, cx);
        }))
        // The human does something else than reading the preview.
        .on_any_mouse_down(cx.listener(|this, _, _, cx| {
            if this.board.preview.hide() {
                cx.notify();
            }
        }))
        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            let space = matches!(
                event,
                ClickEvent::Keyboard(key) if key.button == KeyboardButton::Space
            );
            if space {
                toggle(this, &pressed, window, cx);
            } else {
                this.open_task(&pressed, window, cx);
            }
        }))
        .child(record)
}

/// The keys of what floats: Shift-Tab on its first button goes back to the card.
pub(super) fn keys<E: InteractiveElement>(area: E, cx: &mut Context<Shell>) -> E {
    area.key_context(PREVIEW)
        .on_action(cx.listener(|this, _: &LeavePreview, window, cx| {
            let state = &this.board.preview;
            if state.inside.is_focused(window) {
                state.card_focus.clone().focus(window, cx);
            } else {
                window.focus_prev(cx);
            }
        }))
}

pub(super) fn rect_of(bounds: Bounds<Pixels>) -> Rect {
    Rect {
        x: bounds.left().into(),
        y: bounds.top().into(),
        w: bounds.size.width.into(),
        h: bounds.size.height.into(),
    }
}
