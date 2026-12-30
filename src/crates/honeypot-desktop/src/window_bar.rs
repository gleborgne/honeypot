//! The top of the window: our header takes the place of the title bar of the system. It moves the
//! window, and carries the buttons that minimise, maximise and close it.
//!
//! Windows does the work itself for each area we name ([`WindowControlArea`]): the move, the double
//! click, the menu of a right click, the snap layouts. Elsewhere the bar of gpui-kit does it.

use gpui_kit::component::{IconName, TitleBar};
use gpui_kit::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};

/// Height of the bar while the app starts and in the first-run guide.
pub const SLIM: f32 = 44.;
/// Height of the header of the app.
pub const HEADER: f32 = 56.;

/// Width of a window button, the one Windows gives its own.
const BUTTON: f32 = 46.;

/// The options of a window that draws its bar with [`bar`].
pub fn window_options() -> WindowOptions {
    let options = TitleBar::window_options();
    WindowOptions {
        titlebar: options.titlebar.map(|titlebar| TitlebarOptions {
            title: Some("HoneyPot".into()),
            traffic_light_position: Some(point(px(14.), px((SLIM - 14.) / 2.))),
            ..titlebar
        }),
        // Linux: the desktop draws its own bar unless we ask it not to.
        window_decorations: Some(WindowDecorations::Client),
        ..options
    }
}

/// The bar, `height` high. What is in it moves the window too, except what sits in [`still`].
pub fn bar(height: f32, content: Div) -> AnyElement {
    let content = content.flex_1().min_w_0().h_full();
    if cfg!(windows) {
        return div()
            .flex()
            .flex_none()
            .w_full()
            .h(px(height))
            .child(content.window_control_area(WindowControlArea::Drag))
            // The buttons are drawn over everything, by `controls`: this is their place.
            .child(div().flex_none().w(px(3. * BUTTON)))
            .into_any_element();
    }
    TitleBar::new()
        .h(px(height))
        .border_b_0()
        .bg(transparent_black())
        // Closing the last window goes through `on_window_should_close`, like the system's button.
        .on_close_window(|_, window, cx| {
            if crate::may_close_window(window, cx) {
                window.remove_window();
            }
        })
        .child(content)
        .into_any_element()
}

/// A part of the bar that reacts to clicks: pressing it does not move the window.
///
/// Windows asks what is under the pointer before it gives us the click, and GPUI answers with every
/// area the pointer is on, the ones that only let the wheel through included. So nothing goes through
/// here: with `block_mouse_except_scroll`, a real mouse would move the window instead of clicking.
pub fn still(content: Div) -> Div {
    content.occlude()
}

/// The buttons of the window, `height` high. Drawn last, so a dialog does not cover them: a window
/// can always be put aside or closed. `ink`: their colour, for what is behind them.
pub fn controls(height: f32, ink: theme::Color, window: &Window) -> Option<Div> {
    if !cfg!(windows) || window.is_fullscreen() {
        return None;
    }
    let (size_key, size_icon) = if window.is_maximized() {
        ("ui.window.restore", IconName::WindowRestore)
    } else {
        ("ui.window.maximize", IconName::WindowMaximize)
    };
    let strength = if window.is_window_active() { 1. } else { 0.55 };
    let button = |key: &'static str, name: IconName, area: WindowControlArea| {
        let closes = area == WindowControlArea::Close;
        div()
            .id(key)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(px(BUTTON))
            .h_full()
            .text_color(c(ink).opacity(strength))
            .role(Role::Button)
            .aria_label(tr(key))
            .occlude()
            .window_control_area(area)
            // Windows does the work of a click; this is for a screen reader.
            .on_a11y_action(accesskit::Action::Click, move |_, window, cx| match area {
                WindowControlArea::Min => window.minimize_window(),
                WindowControlArea::Max => window.zoom_window(),
                _ if crate::may_close_window(window, cx) => window.remove_window(),
                _ => {}
            })
            .hover(move |s| {
                if closes {
                    s.bg(c(theme::DANGER)).text_color(c(theme::SURFACE))
                } else {
                    s.bg(c(ink).opacity(0.09))
                }
            })
            .child(gpui_kit::component::Icon::new(name).size(px(15.)))
    };
    Some(
        div()
            .absolute()
            .top_0()
            .right_0()
            .h(px(height))
            .flex()
            .child(button(
                "ui.window.minimize",
                IconName::WindowMinimize,
                WindowControlArea::Min,
            ))
            .child(button(size_key, size_icon, WindowControlArea::Max))
            .child(button(
                "ui.window.close",
                IconName::WindowClose,
                WindowControlArea::Close,
            )),
    )
}
