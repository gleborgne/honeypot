//! What the mouse sends to a program that asks for it (vim, htop, lazygit…).

use alacritty_terminal::term::TermMode;

use crate::session::Spot;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Press(Button),
    Release(Button),
    /// With the button held, if any.
    Move(Option<Button>),
    /// One notch of the wheel.
    WheelUp,
    WheelDown,
}

/// Something the mouse did, and the keys held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mouse {
    pub act: Act,
    pub alt: bool,
    pub ctrl: bool,
}

/// `None`: the program did not ask for it.
pub(crate) fn bytes(mouse: Mouse, spot: Spot, mode: TermMode) -> Option<Vec<u8>> {
    let asked = match mouse.act {
        Act::Move(None) => TermMode::MOUSE_MOTION,
        Act::Move(Some(_)) => TermMode::MOUSE_MOTION | TermMode::MOUSE_DRAG,
        _ => TermMode::MOUSE_MODE,
    };
    if !mode.intersects(asked) {
        return None;
    }
    let number = |button| match button {
        Button::Left => 0,
        Button::Middle => 1,
        Button::Right => 2,
    };
    let code = match mouse.act {
        Act::Press(button) | Act::Release(button) => number(button),
        Act::Move(button) => 32 + button.map_or(3, number),
        Act::WheelUp => 64,
        Act::WheelDown => 65,
    };
    let held = if mouse.alt { 8 } else { 0 } + if mouse.ctrl { 16 } else { 0 };
    let released = matches!(mouse.act, Act::Release(_));
    let (column, row) = (spot.column + 1, spot.row + 1);
    if mode.contains(TermMode::SGR_MOUSE) {
        let end = if released { 'm' } else { 'M' };
        return Some(format!("\x1b[<{};{column};{row}{end}", code + held).into_bytes());
    }
    // The old way: one byte for each number, and no name for the button let go.
    let code: u8 = 32 + held + if released { 3 } else { code };
    let mut bytes = vec![0x1b, b'[', b'M', code];
    for place in [column, row] {
        // Too far to the right for this way: nothing is sent.
        let place = u32::try_from(place + 32).ok()?;
        if mode.contains(TermMode::UTF8_MOUSE) {
            let letter = char::from_u32(place).filter(|_| place < 0x800)?;
            bytes.extend(letter.encode_utf8(&mut [0; 4]).as_bytes());
        } else {
            bytes.push(u8::try_from(place).ok()?);
        }
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPOT: Spot = Spot {
        row: 4,
        column: 9,
        right_half: false,
    };

    fn sent(act: Act, mode: TermMode) -> Option<String> {
        let mouse = Mouse {
            act,
            alt: false,
            ctrl: false,
        };
        bytes(mouse, SPOT, mode).map(|b| String::from_utf8(b).expect("text"))
    }

    #[test]
    fn a_program_gets_only_what_it_asked_for() {
        let press = Act::Press(Button::Left);
        let (drag, hover) = (Act::Move(Some(Button::Left)), Act::Move(None));
        let sgr = TermMode::SGR_MOUSE;
        let asks = |mode| [press, drag, hover].map(|act| sent(act, mode | sgr).is_some());
        assert_eq!(asks(TermMode::empty()), [false, false, false]);
        assert_eq!(asks(TermMode::MOUSE_REPORT_CLICK), [true, false, false]);
        assert_eq!(asks(TermMode::MOUSE_DRAG), [true, true, false]);
        assert_eq!(asks(TermMode::MOUSE_MOTION), [true, true, true]);
    }

    #[test]
    fn the_new_way_names_the_button_let_go() {
        let mode = TermMode::MOUSE_MOTION | TermMode::SGR_MOUSE;
        let of = |act| sent(act, mode).expect("sent");
        assert_eq!(of(Act::Press(Button::Left)), "\x1b[<0;10;5M");
        assert_eq!(of(Act::Release(Button::Right)), "\x1b[<2;10;5m");
        assert_eq!(of(Act::Move(Some(Button::Middle))), "\x1b[<33;10;5M");
        assert_eq!(of(Act::Move(None)), "\x1b[<35;10;5M");
        assert_eq!(of(Act::WheelDown), "\x1b[<65;10;5M");
        let held = Mouse {
            act: Act::Press(Button::Left),
            alt: true,
            ctrl: true,
        };
        assert_eq!(bytes(held, SPOT, mode).expect("sent"), b"\x1b[<24;10;5M");
    }

    #[test]
    fn the_old_way_stops_at_its_last_column() {
        let mode = TermMode::MOUSE_REPORT_CLICK;
        assert_eq!(
            sent(Act::Press(Button::Left), mode).as_deref(),
            Some("\x1b[M *%")
        );
        assert_eq!(
            sent(Act::Release(Button::Left), mode).as_deref(),
            Some("\x1b[M#*%")
        );
        let far = Spot {
            column: 300,
            ..SPOT
        };
        let press = Mouse {
            act: Act::Press(Button::Left),
            alt: false,
            ctrl: false,
        };
        assert_eq!(bytes(press, far, mode), None);
        assert!(bytes(press, far, mode | TermMode::UTF8_MOUSE).is_some());
    }
}
