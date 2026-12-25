//! The shortcut that works outside HoneyPot: the keys are asked of the system, and heard with
//! the window closed. A check (`--quiet`, `--mock`) asks nothing of the system.

use std::time::Duration;

use gpui_kit::*;
use honeypot_view::quick_note::{Combo, GlobalShortcut, KeyRegistry, Refusal, SystemRefusal};

use crate::{prefs, quiet};

#[cfg(any(windows, target_os = "macos"))]
mod system;

/// How often the presses are read.
const PUMP: Duration = Duration::from_millis(60);

/// Takes no key from the computer.
struct Fake {
    /// Another program has them all.
    taken: bool,
}

impl KeyRegistry for Fake {
    fn register(&mut self, _: Combo) -> Result<(), SystemRefusal> {
        if self.taken {
            Err(SystemRefusal::Taken)
        } else {
            Ok(())
        }
    }

    fn unregister(&mut self, _: Combo) {}
}

pub struct GlobalKeys {
    pub shortcut: GlobalShortcut,
}

impl Global for GlobalKeys {}

fn saved() -> Option<Combo> {
    Combo::parse(&prefs::quick_note())
}

#[cfg(any(windows, target_os = "macos"))]
fn system_registry() -> Option<Box<dyn KeyRegistry>> {
    system::System::new().map(|system| Box::new(system) as Box<dyn KeyRegistry>)
}

/// Linux: under Wayland nothing gives a program the keys of the whole desktop.
#[cfg(not(any(windows, target_os = "macos")))]
fn system_registry() -> Option<Box<dyn KeyRegistry>> {
    None
}

/// Takes the saved keys, and lets them go when the app quits. `pressed`: what they do. To call on
/// the main thread.
pub fn start(mock: bool, pressed: impl Fn(&mut App) + 'static, cx: &mut App) {
    let fake = mock || quiet::is_on();
    let registry = if fake {
        Some(Box::new(Fake { taken: false }) as Box<dyn KeyRegistry>)
    } else {
        system_registry()
    };
    let shortcut = GlobalShortcut::new(registry, saved());
    cx.set_global(GlobalKeys { shortcut });
    cx.on_app_quit(|cx| {
        cx.global_mut::<GlobalKeys>().shortcut.release();
        async {}
    })
    .detach();
    if !fake {
        listen(pressed, cx);
    }
}

#[cfg(any(windows, target_os = "macos"))]
fn listen(pressed: impl Fn(&mut App) + 'static, cx: &mut App) {
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(PUMP).await;
            // Several presses while the app was busy open one window.
            if system::was_pressed() {
                cx.update(&pressed);
            }
        }
    })
    .detach();
}

#[cfg(not(any(windows, target_os = "macos")))]
fn listen(_: impl Fn(&mut App) + 'static, _: &mut App) {}

/// The keys the human chose.
pub fn change(combo: Combo, cx: &mut App) -> Result<(), Refusal> {
    let keys = cx.global_mut::<GlobalKeys>();
    keys.shortcut.change(combo, cfg!(target_os = "macos"))?;
    prefs::set_quick_note(combo.name());
    Ok(())
}

pub fn disable(cx: &mut App) {
    cx.global_mut::<GlobalKeys>().shortcut.disable();
    prefs::set_quick_note(String::new());
}

/// The saved keys as the in-app shortcuts are written.
pub fn name(cx: &App) -> Option<String> {
    let keys = cx.try_global::<GlobalKeys>()?;
    keys.shortcut.saved().map(|combo| combo.name())
}

/// `--screen keys-…`: the setting in a state, with nothing asked of the system.
pub fn demo(name: &str, cx: &mut App) {
    let combo = Combo::parse("Ctrl+Alt+K");
    let taken = name == "keys-inactive";
    let registry =
        (name != "keys-unavailable").then(|| Box::new(Fake { taken }) as Box<dyn KeyRegistry>);
    let saved = combo.filter(|_| !matches!(name, "keys-off" | "keys-recording"));
    let shortcut = GlobalShortcut::new(registry, saved);
    cx.set_global(GlobalKeys { shortcut });
}
