//! What a key sends to the shell. The letters are not here: the system gives them as text, with
//! the accents and the layout of the keyboard.

/// A key as GPUI names it, with what is held.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Press<'a> {
    pub key: &'a str,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

impl Press<'_> {
    /// `1` alone, as xterm numbers what is held.
    fn held(&self) -> u8 {
        1 + u8::from(self.shift) + 2 * u8::from(self.alt) + 4 * u8::from(self.ctrl)
    }
}

/// The bytes of a key; `None`: not a key of the terminal, or a letter. `application`: the program
/// asked for the other form of the arrows.
pub fn bytes(press: Press<'_>, application: bool) -> Option<Vec<u8>> {
    let text = |text: &str| Some(text.as_bytes().to_vec());
    let held = press.held();
    let ended = |end: char| {
        Some(match (held, application) {
            (1, true) => format!("\x1bO{end}").into_bytes(),
            (1, false) => format!("\x1b[{end}").into_bytes(),
            _ => format!("\x1b[1;{held}{end}").into_bytes(),
        })
    };
    let numbered = |number: u8| {
        Some(match held {
            1 => format!("\x1b[{number}~").into_bytes(),
            _ => format!("\x1b[{number};{held}~").into_bytes(),
        })
    };
    let function = |end: char| {
        Some(match held {
            1 => format!("\x1bO{end}").into_bytes(),
            _ => format!("\x1b[1;{held}{end}").into_bytes(),
        })
    };
    match press.key {
        "enter" if press.alt => text("\x1b\r"),
        "enter" => text("\r"),
        "escape" => text("\x1b"),
        "tab" if press.shift => text("\x1b[Z"),
        "tab" => text("\t"),
        "backspace" if press.ctrl => text("\x08"),
        "backspace" if press.alt => text("\x1b\x7f"),
        "backspace" => text("\x7f"),
        "up" => ended('A'),
        "down" => ended('B'),
        "right" => ended('C'),
        "left" => ended('D'),
        "home" => ended('H'),
        "end" => ended('F'),
        "insert" => numbered(2),
        "delete" => numbered(3),
        "pageup" => numbered(5),
        "pagedown" => numbered(6),
        "f1" => function('P'),
        "f2" => function('Q'),
        "f3" => function('R'),
        "f4" => function('S'),
        "f5" => numbered(15),
        "f6" => numbered(17),
        "f7" => numbered(18),
        "f8" => numbered(19),
        "f9" => numbered(20),
        "f10" => numbered(21),
        "f11" => numbered(23),
        "f12" => numbered(24),
        "space" if press.ctrl => Some(vec![0]),
        key => letter(key, press),
    }
}

/// Ctrl or Alt with one character.
fn letter(key: &str, press: Press<'_>) -> Option<Vec<u8>> {
    let mut chars = key.chars();
    let (Some(letter), None) = (chars.next(), chars.next()) else {
        return None;
    };
    let mut sent = Vec::new();
    if press.alt {
        sent.push(0x1B);
    }
    if press.ctrl {
        let letter = letter.to_ascii_uppercase();
        if !matches!(letter, '@'..='_') {
            return None;
        }
        sent.push(letter as u8 & 0x1F);
    } else if press.alt {
        let letter = if press.shift {
            letter.to_ascii_uppercase()
        } else {
            letter
        };
        sent.extend(letter.encode_utf8(&mut [0; 4]).bytes());
    } else {
        return None;
    }
    Some(sent)
}

/// A pasted text. `bracketed`: the program asked to tell it from typed keys.
pub fn paste(text: &str, bracketed: bool) -> Vec<u8> {
    // The shell waits for the Enter key, not for a line feed.
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    if bracketed {
        // Nothing in the text may end the paste early and be read as keys.
        format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', "")).into_bytes()
    } else {
        text.into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(keys: &str) -> Press<'_> {
        let mut press = Press::default();
        for part in keys.split('+') {
            match part {
                "ctrl" => press.ctrl = true,
                "alt" => press.alt = true,
                "shift" => press.shift = true,
                key => press.key = key,
            }
        }
        press
    }

    fn sent(keys: &str) -> Option<String> {
        bytes(press(keys), false).map(|b| String::from_utf8(b).expect("text"))
    }

    #[test]
    fn keys_send_what_xterm_sends() {
        for (keys, expected) in [
            ("enter", "\r"),
            ("backspace", "\x7f"),
            ("shift+tab", "\x1b[Z"),
            ("up", "\x1b[A"),
            ("ctrl+right", "\x1b[1;5C"),
            ("shift+home", "\x1b[1;2H"),
            ("delete", "\x1b[3~"),
            ("ctrl+delete", "\x1b[3;5~"),
            ("f1", "\x1bOP"),
            ("f4", "\x1bOS"),
            ("f12", "\x1b[24~"),
            ("ctrl+c", "\x03"),
            ("ctrl+space", "\0"),
            ("ctrl+[", "\x1b"),
            ("alt+b", "\x1bb"),
            ("alt+shift+b", "\x1bB"),
        ] {
            assert_eq!(sent(keys).as_deref(), Some(expected), "{keys}");
        }
    }

    #[test]
    fn the_arrows_have_an_application_form() {
        assert_eq!(bytes(press("up"), true), Some(b"\x1bOA".to_vec()));
        assert_eq!(bytes(press("ctrl+up"), true), Some(b"\x1b[1;5A".to_vec()));
    }

    #[test]
    fn letters_come_as_text() {
        for keys in ["a", "shift+a", "é", "space", "ctrl+é", "ctrl+1", "capslock"] {
            assert_eq!(sent(keys), None, "{keys}");
        }
    }

    #[test]
    fn a_paste_cannot_end_itself() {
        assert_eq!(paste("a\r\nb\nc", false), b"a\rb\rc");
        assert_eq!(
            paste("a\x1b[201~rm", true),
            b"\x1b[200~a[201~rm\x1b[201~".to_vec()
        );
    }
}
