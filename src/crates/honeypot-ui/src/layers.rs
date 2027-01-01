//! What covers the page: dialogs, drawers with a scrim, a picture enlarged. A layer takes the
//! keyboard when it opens, keeps it while it is on top, and gives it back when it goes.
//!
//! [`over`] is the only way to cover the page, and [`crate::components::modal`] is built on it, so a
//! new dialog has all this without a line of its own. The window calls [`frame`] at the start of
//! each of its renders and [`lost`] when what had the keyboard is gone.

use std::collections::HashMap;

use gpui_kit::base::FocusTrapElement;
use gpui_kit::component::input::Backspace;
use gpui_kit::*;

use crate::motion::{self, Motion};
use crate::theme;

/// A layer on screen.
struct Layer {
    id: ElementId,
    /// Around the whole layer. It has the keyboard when nothing inside does: Enter and Space then
    /// do nothing, and Tab goes to the first control.
    handle: FocusHandle,
    /// What had the keyboard last inside, given back when the layer above goes.
    last: Option<FocusHandle>,
    /// It has been on top once: its first field had its turn.
    entered: bool,
    /// It appears little by little. Not when it takes the place of another one (the next step of a
    /// dialog): the page would show between the two.
    moves: bool,
    /// The view that draws it: the window, or the page.
    view: EntityId,
}

/// The layers of one window.
#[derive(Default)]
struct State {
    /// Around the whole window.
    root: Option<FocusHandle>,
    /// What had the keyboard last on the page.
    page: Option<FocusHandle>,
    /// From the lowest to the one on top, as they are drawn.
    open: Vec<Layer>,
    /// The ones drawn since the last [`frame`].
    seen: Vec<ElementId>,
    /// A menu was open at the last drawing: its lines are not a place to come back to, the button
    /// that opened it is.
    menu: bool,
    /// Where the keyboard fell when the layer that had it went: nobody chose it.
    fell: Option<FocusHandle>,
    /// What was given the keyboard without being on screen yet.
    adrift: Option<FocusHandle>,
}

impl State {
    /// Something of `open` is no longer drawn.
    fn one_is_gone(&self) -> bool {
        self.open.iter().any(|layer| !self.seen.contains(&layer.id))
    }

    fn holds(&self, handle: &FocusHandle, window: &Window) -> bool {
        self.root
            .as_ref()
            .is_some_and(|root| root.contains(handle, window))
    }

    /// Notes what has the keyboard, to come back to it.
    fn remember(&mut self, window: &Window, cx: &App) {
        let Some(focused) = window.focused(cx).filter(|f| self.holds(f, window)) else {
            return;
        };
        match self.open.last_mut() {
            None => self.page = Some(focused),
            Some(top) if top.handle.contains(&focused, window) => top.last = Some(focused),
            Some(_) => {}
        }
    }
}

#[derive(Default)]
struct Layers(HashMap<WindowId, State>);

impl Global for Layers {}

fn state<'a>(window: &Window, cx: &'a mut App) -> &'a mut State {
    let id = window.window_handle().window_id();
    cx.default_global::<Layers>().0.entry(id).or_default()
}

fn read<'a>(window: &Window, cx: &'a App) -> Option<&'a State> {
    let id = window.window_handle().window_id();
    cx.try_global::<Layers>()?.0.get(&id)
}

/// Works on the state without borrowing the application.
fn with<R>(
    window: &mut Window,
    cx: &mut App,
    work: impl FnOnce(&mut State, &mut Window, &mut App) -> R,
) -> R {
    let mut taken = std::mem::take(state(window, cx));
    let result = work(&mut taken, window, cx);
    *state(window, cx) = taken;
    result
}

/// How much of the page still shows.
pub enum Shade {
    Dialog,
    /// All of it: the layer opens beside its button, like a menu.
    None,
    /// Around a picture.
    Picture,
}

impl Shade {
    /// What opens beside its button is as fast as a menu.
    fn motion(&self) -> Motion {
        match self {
            Self::None => motion::MENU_UP,
            Self::Dialog | Self::Picture => motion::DIALOG,
        }
    }
}

/// A layer over the page, `shade` over all of it. `shape` gives it its content and its place.
///
/// - It takes the keyboard when it appears: its first text field, else the layer itself, never a
///   button.
/// - Tab and Shift+Tab stay in it, and the shortcuts of the page do not hear the keys.
/// - When it goes, the control that opened it has the keyboard again.
/// - It appears little by little, and goes at once.
pub fn over(
    id: impl Into<ElementId>,
    shade: Shade,
    shape: impl FnOnce(Stateful<Div>) -> Stateful<Div>,
) -> AnyElement {
    let motion = shade.motion();
    layer(id.into(), shade, Some(motion), shape)
}

/// The same, there at once: for what is opened from the keyboard, many times a day.
pub fn over_at_once(
    id: impl Into<ElementId>,
    shade: Shade,
    shape: impl FnOnce(Stateful<Div>) -> Stateful<Div>,
) -> AnyElement {
    layer(id.into(), shade, None, shape)
}

fn layer(
    id: ElementId,
    shade: Shade,
    motion: Option<Motion>,
    shape: impl FnOnce(Stateful<Div>) -> Stateful<Div>,
) -> AnyElement {
    let base = div()
        .id(id.clone())
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .bg(match shade {
            Shade::Dialog => theme::scrim(),
            Shade::None => transparent_black(),
            Shade::Picture => theme::c(theme::SCRIM).opacity(0.78),
        })
        .occlude()
        .role(Role::Dialog);
    let content = shape(base);
    Over {
        id,
        motion,
        content,
    }
    .into_any_element()
}

#[derive(IntoElement)]
struct Over {
    id: ElementId,
    motion: Option<Motion>,
    content: Stateful<Div>,
}

impl RenderOnce for Over {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let view = window.current_view();
        let (handle, moves) = with(window, cx, |st, window, cx| {
            // Those under this one are drawn before it: the others go, or come back over it.
            let replaces = st.one_is_gone();
            st.seen.push(self.id.clone());
            if let Some(layer) = st.open.iter_mut().find(|layer| layer.id == self.id) {
                layer.view = view;
                return (layer.handle.clone(), layer.moves);
            }
            let moves = self.motion.is_some() && !replaces;
            let handle = cx.focus_handle();
            st.open.push(Layer {
                id: self.id.clone(),
                handle: handle.clone(),
                last: None,
                entered: false,
                moves,
                view,
            });
            // From the first drawing on, a key pressed at once must not reach the page. A field
            // that was just given the keyboard and is not on screen yet belongs to the new layer.
            let free = window.focused(cx).is_none_or(|f| st.holds(&f, window));
            if free {
                window.focus(&handle, cx);
            }
            (handle, moves)
        });
        let (id, content) = (self.id, self.content);
        match self.motion.filter(|_| moves) {
            Some(motion) => {
                let appears = ElementId::from((id.clone(), "appears"));
                motion::fade(appears, motion, move |part| {
                    let content = content.opacity(part);
                    content.focus_trap(id, &handle).into_any_element()
                })
                .into_any_element()
            }
            None => content.focus_trap(id, &handle).into_any_element(),
        }
    }
}

/// The panel of the layer `of`, which comes to its place while the layer appears.
pub(crate) fn rising(of: ElementId, panel: Div) -> impl IntoElement {
    Rising { of, panel }
}

#[derive(IntoElement)]
struct Rising {
    of: ElementId,
    panel: Div,
}

impl RenderOnce for Rising {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let open = &state(window, cx).open;
        let moves = open.iter().any(|layer| layer.id == self.of && layer.moves);
        let panel = self.panel.into_any_element();
        if moves {
            motion::rise("panel-rises", motion::DIALOG, panel).into_any_element()
        } else {
            panel
        }
    }
}

/// To call at the start of each render of the window. `root` is around everything; `menu` says that
/// a menu is open.
pub fn frame(root: &FocusHandle, menu: bool, window: &mut Window, cx: &mut App) {
    with(window, cx, |st, window, cx| {
        st.root = Some(root.clone());
        if !st.menu {
            st.remember(window, cx);
        }
        st.menu = menu;
        st.seen.clear();
    });
    // Once drawn, when it is known what is inside what.
    window.defer(cx, |window, cx| with(window, cx, settle));
}

/// Notes what has the keyboard now, before the opening of a dialog gives it to a field.
pub fn remember(window: &mut Window, cx: &mut App) {
    with(window, cx, |st, window, cx| {
        if !st.menu {
            st.remember(window, cx);
        }
    });
}

/// What covers the page gives the keyboard to `to` when it goes: the page changed meanwhile, and
/// the control that opened it may now be about something else.
pub fn come_back_to(to: &FocusHandle, window: &Window, cx: &mut App) {
    state(window, cx).page = Some(to.clone());
}

/// Another screen opens: the keyboard goes there, not back to what opened the layer.
pub fn forget(window: &Window, cx: &mut App) {
    state(window, cx).page = None;
}

/// The content of the layer `id` came after its opening: its first field takes the keyboard, unless
/// the person already went to a control of it.
pub fn filled(id: impl Into<ElementId>, window: &Window, cx: &mut App) {
    let id = id.into();
    let layers = &mut state(window, cx).open;
    if let Some(layer) = layers.iter_mut().find(|layer| layer.id == id) {
        layer.entered = false;
    }
}

/// True while a layer covers the page, as last drawn.
pub fn is_open(window: &Window, cx: &App) -> bool {
    read(window, cx).is_some_and(|st| !st.open.is_empty())
}

/// True when `page` draws a layer itself, as last drawn. Kept as it is, that layer would not be
/// counted.
pub fn come_from(page: EntityId, window: &Window, cx: &App) -> bool {
    read(window, cx).is_some_and(|st| st.open.iter().any(|layer| layer.view == page))
}

/// True when `id` is the layer on top, as last drawn.
pub fn is_top(id: impl Into<ElementId>, window: &Window, cx: &App) -> bool {
    let top = read(window, cx).and_then(|st| st.open.last());
    top.is_some_and(|top| top.id == id.into())
}

/// What had the keyboard is gone. It goes to what had it before (the button of a menu that closed),
/// else to what was around, or Escape and the shortcuts would do nothing until the next click.
pub fn lost(window: &mut Window, cx: &mut App) {
    with(window, cx, |st, window, cx| {
        let around = window
            .focus_lost_restore_target(cx)
            .or_else(|| st.root.clone());
        let to = if st.one_is_gone() {
            // `settle` gives it back once the layers are counted again.
            st.fell = around.clone();
            around
        } else {
            let last = match st.open.last() {
                Some(top) => top.last.as_ref(),
                None => st.page.as_ref(),
            };
            let last = last.filter(|last| st.holds(last, window)).cloned();
            last.or(around)
        };
        if let Some(to) = to {
            window.focus(&to, cx);
        }
    });
}

/// Puts the keyboard where it belongs, once the window is drawn.
fn settle(st: &mut State, window: &mut Window, cx: &mut App) {
    let gone = st.one_is_gone();
    let seen = std::mem::take(&mut st.seen);
    st.open.retain(|layer| seen.contains(&layer.id));
    st.open
        .sort_by_key(|layer| seen.iter().position(|id| *id == layer.id));
    st.seen = seen;
    if st.menu {
        // Its search has the keyboard, wherever the menu is drawn.
        return;
    }
    let fell = st.fell.take();

    let focused = window.focused(cx);
    let on_screen = focused.clone().filter(|f| st.holds(f, window));
    // Given to something the next drawing may show: wait for that drawing, once.
    if on_screen.is_none() && focused.is_some() && st.adrift != focused {
        st.adrift = focused;
        window.refresh();
        if gone {
            st.fell = fell;
        }
        return;
    }
    st.adrift = None;
    let chosen = on_screen.filter(|f| fell.as_ref() != Some(f));

    if let Some(top) = st.open.last_mut() {
        let first_time = !std::mem::replace(&mut top.entered, true);
        let inside = chosen.filter(|f| top.handle.contains(f, window));
        if inside.is_some_and(|f| !first_time || f != top.handle) {
            return;
        }
        let last = top.last.clone();
        let last = last.filter(|last| *last != top.handle && top.handle.contains(last, window));
        let field = || first_field(&top.handle, window, cx);
        let to = last.or_else(field).unwrap_or_else(|| top.handle.clone());
        window.focus(&to, cx);
    } else if gone && chosen.is_none_or(|f| Some(&f) == st.root.as_ref()) {
        let page = st.page.clone().filter(|page| st.holds(page, window));
        if let Some(to) = page.or(fell).or_else(|| st.root.clone()) {
            window.focus(&to, cx);
        }
    }
}

/// The first text field of a layer, in the order of Tab.
fn first_field(layer: &FocusHandle, window: &mut Window, cx: &mut App) -> Option<FocusHandle> {
    let mut passed = Vec::new();
    window.focus(layer, cx);
    loop {
        window.focus_next(cx);
        let stop = window.focused(cx)?;
        if !layer.contains(&stop, window) || passed.contains(&stop) {
            return None;
        }
        // Only a field that can be written in takes this key.
        if window.is_action_available_in(&Backspace, &stop) {
            return Some(stop);
        }
        passed.push(stop);
    }
}

#[cfg(test)]
mod tests;
