//! The right click: on what has a button "…", it opens the menu of that button, where the mouse is.

use gpui_kit::*;

use crate::app::Shell;
use crate::screens::pickers::{Menu, below};

/// A right click on `element` opens `menu`, the one its button "…" opens.
pub fn by_right_click<E: InteractiveElement>(element: E, menu: Menu, cx: &mut Context<Shell>) -> E {
    on_right_click(element, cx, move |shell, at, cx| open(shell, menu, at, cx))
}

/// The same, for a menu that needs more than its name to open.
pub fn on_right_click<E: InteractiveElement>(
    element: E,
    cx: &mut Context<Shell>,
    act: impl Fn(&mut Shell, Point<Pixels>, &mut Context<Shell>) + 'static,
) -> E {
    element.on_mouse_down(
        MouseButton::Right,
        cx.listener(move |shell, event: &MouseDownEvent, _, cx| {
            // What this one stands in may have a menu too.
            cx.stop_propagation();
            act(shell, event.position, cx);
        }),
    )
}

/// Opens `menu` at the mouse.
pub fn open(shell: &mut Shell, menu: Menu, at: Point<Pixels>, cx: &mut Context<Shell>) {
    // The previews that float beside the mouse would cover it.
    shell.thread.tip.hide();
    shell.points.tip.hide();
    shell.open_menu = Some(menu);
    shell.menu_at = Some((menu, at));
    cx.notify();
}

/// Where the open `menu` was asked for with a right click; `None`: with its button.
pub fn asked_at(shell: &Shell, menu: Menu) -> Option<Point<Pixels>> {
    let (of, at) = shell.menu_at?;
    (of == menu).then_some(at)
}

/// The list of `menu`: at the mouse after a right click, else under its button, `top` lower than
/// the top of that button.
pub fn placed(shell: &Shell, menu: Menu, list: Stateful<Div>, top: Option<Pixels>) -> Div {
    match asked_at(shell, menu) {
        Some(at) => at_mouse(at, list),
        None => {
            let list = below(list, true);
            match top {
                Some(top) => list.top(top),
                None => list,
            }
        }
    }
}

pub fn at_mouse(at: Point<Pixels>, list: Stateful<Div>) -> Div {
    div().absolute().child(deferred(
        anchored()
            .position(at)
            .snap_to_window_with_margin(px(8.))
            .child(list),
    ))
}
