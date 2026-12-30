//! Puts a visual theme on the app: our screens, the controls of gpui-kit, the editors and the
//! title bar that Windows draws.

use gpui_kit::component::{Theme as KitTheme, ThemeMode};
use gpui_kit::*;
use honeypot_ui::theme::{self, c};
use honeypot_view::appearance::Appearance;
use honeypot_view::theme::{Theme, active, set_active};
use honeypot_view::theme_library::ThemeLibrary;

use crate::{code_colors, prefs};

/// The look the app has now, and where the imported ones are.
struct Look {
    chosen: Appearance,
    library: ThemeLibrary,
}

impl Global for Look {}

pub fn chosen(cx: &App) -> Appearance {
    cx.global::<Look>().chosen.clone()
}

pub fn library(cx: &App) -> ThemeLibrary {
    cx.global::<Look>().library.clone()
}

fn mock_folder() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("honeypot-mock-themes-{}", std::process::id()))
}

/// When the mock ends: its themes go with it.
pub fn remove_mock_library() {
    let _ = std::fs::remove_dir_all(mock_folder());
}

/// The library of the mock: a folder of its own, with samples for `--screen appearance-themes`.
pub fn mock_library(screen: Option<&str>) -> ThemeLibrary {
    let folder = mock_folder();
    if screen == Some("appearance-themes") {
        let _ = std::fs::create_dir_all(&folder);
        for (id, text) in [
            ("theme-ocean", include_str!("../assets/themes/ocean.yaml")),
            ("theme-paper", include_str!("../assets/themes/paper.yaml")),
            ("theme-broken", include_str!("../assets/themes/broken.yaml")),
        ] {
            let _ = std::fs::write(folder.join(format!("{id}.yaml")), text);
        }
    }
    ThemeLibrary::new(folder)
}

/// Gives the app its first look, before any window opens.
pub fn start(chosen: Appearance, library: ThemeLibrary, cx: &mut App) {
    // Its file is gone or broken: "System" is what the human sees, so it is the one chosen.
    let chosen = match chosen.theme(false, &library) {
        Some(_) => chosen,
        None => Appearance::System,
    };
    cx.set_global(Look { chosen, library });
    apply_chosen(cx);
}

/// The human chose a look: it shows at once, and this machine remembers it.
pub fn choose(choice: Appearance, window: &Window, cx: &mut App) {
    prefs::set_appearance(choice.clone());
    cx.global_mut::<Look>().chosen = choice;
    apply_chosen(cx);
    title_bar(window);
    // The one in use refuses: it was just done.
    for other in cx.windows() {
        let _ = other.update(cx, |_, window, _| title_bar(window));
    }
}

fn apply_chosen(cx: &mut App) {
    let system_is_dark = matches!(
        cx.window_appearance(),
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    );
    let library = library(cx);
    let theme = chosen(cx)
        .theme(system_is_dark, &library)
        .or_else(|| Appearance::System.theme(system_is_dark, &library));
    apply(theme.unwrap_or_else(Theme::light), cx);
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
    if active().has_the_colors_of(&Theme::light()) {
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
