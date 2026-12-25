//! The keys of the whole computer, on Windows and macOS, through `global-hotkey`.

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{Error, GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use honeypot_view::quick_note::{Combo, Key, KeyRegistry, SystemRefusal};

pub struct System(GlobalHotKeyManager);

impl System {
    /// `None` when the system refuses to listen at all.
    pub fn new() -> Option<Self> {
        GlobalHotKeyManager::new()
            .map_err(|error| eprintln!("honeypot-desktop: no global shortcut: {error}"))
            .ok()
            .map(Self)
    }
}

fn hotkey(combo: Combo) -> HotKey {
    let mut held = Modifiers::empty();
    held.set(Modifiers::CONTROL, combo.ctrl);
    held.set(Modifiers::META, combo.meta);
    held.set(Modifiers::ALT, combo.alt);
    held.set(Modifiers::SHIFT, combo.shift);
    HotKey::new(Some(held), code(combo.key))
}

fn code(key: Key) -> Code {
    const LETTERS: [Code; 26] = [
        Code::KeyA,
        Code::KeyB,
        Code::KeyC,
        Code::KeyD,
        Code::KeyE,
        Code::KeyF,
        Code::KeyG,
        Code::KeyH,
        Code::KeyI,
        Code::KeyJ,
        Code::KeyK,
        Code::KeyL,
        Code::KeyM,
        Code::KeyN,
        Code::KeyO,
        Code::KeyP,
        Code::KeyQ,
        Code::KeyR,
        Code::KeyS,
        Code::KeyT,
        Code::KeyU,
        Code::KeyV,
        Code::KeyW,
        Code::KeyX,
        Code::KeyY,
        Code::KeyZ,
    ];
    const DIGITS: [Code; 10] = [
        Code::Digit0,
        Code::Digit1,
        Code::Digit2,
        Code::Digit3,
        Code::Digit4,
        Code::Digit5,
        Code::Digit6,
        Code::Digit7,
        Code::Digit8,
        Code::Digit9,
    ];
    const FUNCTIONS: [Code; 12] = [
        Code::F1,
        Code::F2,
        Code::F3,
        Code::F4,
        Code::F5,
        Code::F6,
        Code::F7,
        Code::F8,
        Code::F9,
        Code::F10,
        Code::F11,
        Code::F12,
    ];
    match key {
        Key::Letter(c) => LETTERS[usize::from(c as u8 - b'A')],
        Key::Digit(d) => DIGITS[usize::from(d)],
        Key::Function(n) => FUNCTIONS[usize::from(n - 1)],
        Key::Space => Code::Space,
    }
}

/// Ctrl+Alt is AltGr on many keyboards: these keys would no longer type their character.
#[cfg(windows)]
fn types_a_character(combo: Combo) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyboardLayout, MAPVK_VK_TO_VSC, MapVirtualKeyExW, ToUnicodeEx, VK_CONTROL, VK_MENU,
        VK_SHIFT, VK_SPACE,
    };

    if !(combo.ctrl && combo.alt) || combo.meta {
        return false;
    }
    let key = match combo.key {
        Key::Letter(c) => u32::from(c as u8),
        Key::Digit(d) => u32::from(b'0' + d),
        Key::Space => u32::from(VK_SPACE),
        Key::Function(_) => return false,
    };
    let mut held = [0u8; 256];
    held[usize::from(VK_CONTROL)] = 0x80;
    held[usize::from(VK_MENU)] = 0x80;
    if combo.shift {
        held[usize::from(VK_SHIFT)] = 0x80;
    }
    let mut typed = [0u16; 8];
    // SAFETY: the buffers have the sizes given; flag 4 leaves the dead keys as they were.
    let count = unsafe {
        let layout = GetKeyboardLayout(0);
        let scan = MapVirtualKeyExW(key, MAPVK_VK_TO_VSC, layout);
        ToUnicodeEx(
            key,
            scan,
            held.as_ptr(),
            typed.as_mut_ptr(),
            typed.len() as i32,
            4,
            layout,
        )
    };
    // A negative count is a dead key, which types too.
    count < 0 || count > 0 && !char::from_u32(u32::from(typed[0])).is_some_and(char::is_control)
}

#[cfg(not(windows))]
fn types_a_character(_: Combo) -> bool {
    false
}

impl KeyRegistry for System {
    fn register(&mut self, combo: Combo) -> Result<(), SystemRefusal> {
        if types_a_character(combo) {
            return Err(SystemRefusal::TypesACharacter);
        }
        self.0.register(hotkey(combo)).map_err(|error| match error {
            Error::AlreadyRegistered(_) => SystemRefusal::Taken,
            other => SystemRefusal::Failed(other.to_string()),
        })
    }

    fn unregister(&mut self, combo: Combo) {
        if let Err(error) = self.0.unregister(hotkey(combo)) {
            eprintln!("honeypot-desktop: cannot release the shortcut: {error}");
        }
    }
}

/// Whether the keys were pressed since the last call.
pub fn was_pressed() -> bool {
    let mut pressed = false;
    while let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
        pressed |= event.state() == HotKeyState::Pressed;
    }
    pressed
}
