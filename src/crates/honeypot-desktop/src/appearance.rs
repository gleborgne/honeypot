//! Puts a visual theme on the app: our screens, the controls of gpui-kit, the editors and the
//! title bar that Windows draws.

use gpui_kit::component::{Theme as KitTheme, ThemeMode};
use gpui_kit::*;
use honeypot_ui::theme::{self, c};
use honeypot_view::appearance::Appearance;
use honeypot_view::theme::{Theme, active, set_active};

use crate::{code_colors, prefs};

/// The look the app has now.
struct Chosen(Appearance);

impl Global for Chosen {}

pub fn chosen(cx: &App) -> Appearance {
    cx.global::<Chosen>().0.clone()
}

/// Gives the app its first look, before any window opens.
pub fn start(choice: Appearance, cx: &mut App) {
    cx.set_global(Chosen(choice));
    apply_chosen(cx);
}

/// The human chose a look: it shows at once, and this machine remembers it.
pub fn choose(choice: Appearance, window: &Window, cx: &mut App) {
    prefs::set_appearance(choice.clone());
    start(choice, cx);
    title_bar(window);
}

fn apply_chosen(cx: &mut App) {
    let system_is_dark = matches!(
        cx.window_appearance(),
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    );
    apply(chosen(cx).theme(system_is_dark), cx);
    cx.refresh_windows();
}

/// Draws everything with `theme` from now on.
fn apply(theme: Theme, cx: &mut App) {
    let mode = if theme.dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    set_active(theme);
    // Brings the colors of the kit for this mode; ours go over them.
    KitTheme::change(mode, None, cx);
    KitTheme::update(cx, dress);
    code_colors::set_editor_colors(cx);
}

/// Our colors and fonts, on the controls of gpui-kit that the screens use.
fn dress(kit: &mut KitTheme) {
    kit.font_family = theme::sans();
    kit.mono_font_family = theme::mono();
    // The light theme of the kit is the one the screens were drawn with.
    if !active().dark {
        return;
    }
    let colors = &mut kit.colors;
    colors.background = c(theme::SURFACE);
    colors.foreground = c(theme::TEXT);
    colors.border = c(theme::BORDER);
    colors.input = c(theme::BORDER_STRONG);
    colors.caret = c(theme::TEXT);
    colors.ring = c(theme::FOCUS_RING);
    colors.selection = c(theme::RUNNING).opacity(0.35);
    colors.muted = c(theme::SURFACE_MUTED);
    colors.muted_foreground = c(theme::PLACEHOLDER);
    colors.accent = c(theme::SURFACE_MUTED);
    colors.accent_foreground = c(theme::TEXT);
    colors.popover = c(theme::SURFACE);
    colors.popover_foreground = c(theme::TEXT);
    colors.primary = c(theme::TEXT);
    colors.primary_hover = c(theme::PRIMARY_HOVER);
    colors.primary_active = c(theme::PRIMARY_HOVER);
    colors.primary_foreground = c(theme::SURFACE);
    colors.secondary = c(theme::SURFACE_MUTED);
    colors.secondary_hover = c(theme::BORDER);
    colors.secondary_active = c(theme::BORDER);
    colors.secondary_foreground = c(theme::TEXT);
    colors.link = c(theme::LINK);
    colors.link_hover = c(theme::LINK_HOVER);
    colors.link_active = c(theme::LINK_HOVER);
    colors.list = c(theme::SURFACE);
    colors.list_even = c(theme::SURFACE_SOFT);
    colors.list_head = c(theme::SURFACE_MUTED);
    colors.list_hover = c(theme::SURFACE_MUTED);
    colors.list_active = c(theme::SURFACE_MUTED);
    colors.list_active_border = c(theme::BORDER_STRONG);
    colors.table = c(theme::SURFACE);
    colors.table_even = c(theme::SURFACE_SOFT);
    colors.table_head = c(theme::SURFACE_MUTED);
    colors.table_head_foreground = c(theme::TEXT_STRONG_MUTED);
    colors.table_hover = c(theme::SURFACE_MUTED);
    colors.table_row_border = c(theme::BORDER);
    colors.scrollbar = c(theme::SURFACE).opacity(0.);
    colors.scrollbar_thumb = c(theme::BORDER_STRONG);
    colors.scrollbar_thumb_hover = c(theme::PLACEHOLDER);
    colors.danger = c(theme::DANGER);
    colors.success = c(theme::SUCCESS);
    colors.warning = c(theme::ACCENT);
    colors.info = c(theme::RUNNING);
    colors.overlay = theme::scrim();
}

/// Keeps `window` in the chosen look, also when the system goes from light to dark.
pub fn follow(window: &mut Window, cx: &mut App) {
    // The system may have changed while no window was open.
    apply_chosen(cx);
    title_bar(window);
    window
        .observe_window_appearance(|window, cx| {
            apply_chosen(cx);
            // GPUI gives the title bar the colors of the system right after this call.
            window
                .spawn(cx, async |cx| {
                    let _ = cx.update(|window, _| title_bar(window));
                })
                .detach();
        })
        .detach();
}

/// GPUI only follows the system: a dark app on a light Windows would keep a white bar.
#[cfg(windows)]
fn title_bar(window: &Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};

    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    let dark = i32::from(active().dark);
    // SAFETY: the window is open, and Windows reads the 4 bytes of `dark` before it returns. When
    // it refuses, the bar only keeps its color.
    unsafe {
        DwmSetWindowAttribute(
            handle.hwnd.get() as _,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&raw const dark).cast(),
            size_of::<i32>() as u32,
        );
    }
}

#[cfg(not(windows))]
fn title_bar(_: &Window) {}
