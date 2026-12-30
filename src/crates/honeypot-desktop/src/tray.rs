//! The tray icon: the only way back to the app once its window is closed.

use gpui_kit::*;
use honeypot_ui::i18n::tr;
use std::time::Duration;
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, TrayIconBuilder, TrayIconEvent};

/// Whether this desktop shows tray icons. Always true on Windows and macOS; on Linux it depends on
/// the desktop (GNOME has none without an extension). Without a tray, closing the window must end
/// the app: it would otherwise keep running with no way to reach it.
///
/// `at_sign_in`: the app starts with the session, maybe before the desktop is complete. Gives the
/// tray some seconds to come.
#[cfg(target_os = "linux")]
pub fn is_shown(at_sign_in: bool) -> bool {
    let tries = if at_sign_in { 20 } else { 1 };
    (0..tries).any(|n| {
        if n > 0 {
            std::thread::sleep(Duration::from_millis(500));
        }
        has_watcher()
    })
}

#[cfg(target_os = "linux")]
fn has_watcher() -> bool {
    let asked = zbus::blocking::Connection::session().and_then(|bus| {
        bus.call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "NameHasOwner",
            &("org.kde.StatusNotifierWatcher",),
        )?
        .body()
        .deserialize::<bool>()
    });
    asked.unwrap_or(false)
}

#[cfg(not(target_os = "linux"))]
pub fn is_shown(_at_sign_in: bool) -> bool {
    true
}

/// Shows the icon and its menu for the whole life of the process. It belongs to this app (not to
/// the service). To call on the main thread.
pub fn start(show: impl Fn(&mut App) + 'static, quit: impl Fn(&mut App) + 'static, cx: &mut App) {
    let menu = Menu::new();
    let show_item = MenuItem::new(tr("ui.tray.show"), true, None);
    let quit_item = MenuItem::new(tr("ui.tray.quit"), true, None);
    menu.append_items(&[&show_item, &quit_item])
        .expect("tray menu");
    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip(if crate::identity::IS_DEV {
            tr("ui.tray.tooltip_dev")
        } else {
            tr("ui.tray.tooltip")
        })
        .with_icon(image())
        .build()
        .expect("tray icon");
    let (show_id, quit_id) = (show_item.id().clone(), quit_item.id().clone());

    // The tray-icon channels are polled; no event loop of its own on Windows.
    cx.spawn(async move |cx| {
        let _tray = tray; // keep the icon alive for the whole process
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            while let Ok(event) = MenuEvent::receiver().try_recv() {
                if event.id == show_id {
                    cx.update(&show);
                } else if event.id == quit_id {
                    cx.update(&quit);
                }
            }
            while let Ok(event) = TrayIconEvent::receiver().try_recv() {
                if opens(&event) {
                    cx.update(&show);
                }
            }
        }
    })
    .detach();
}

/// A double-click opens the window. Linux desktops report no double-click, only the click that
/// activates the icon.
fn opens(event: &TrayIconEvent) -> bool {
    match event {
        TrayIconEvent::DoubleClick { .. } => true,
        TrayIconEvent::Click { button, .. } => {
            cfg!(target_os = "linux") && *button == tray_icon::MouseButton::Left
        }
        _ => false,
    }
}

/// The HoneyPot logo, decoded from the embedded 32 px PNG.
fn image() -> Icon {
    let rgba =
        image::load_from_memory_with_format(honeypot_ui::logo::PNG_32, image::ImageFormat::Png)
            .expect("the embedded logo is a valid PNG")
            .into_rgba8();
    let (w, h) = rgba.dimensions();
    Icon::from_rgba(rgba.into_raw(), w, h).expect("valid icon buffer")
}
