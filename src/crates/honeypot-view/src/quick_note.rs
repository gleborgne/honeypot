//! "Note a point from anywhere": the small window a key opens outside HoneyPot. Which task it
//! offers, what the note becomes (a point of a task, or a new task) and which keys may open it.
//! A point it writes is the note of [`crate::points`].

use honeypot_client::board::BoardTask;
use honeypot_i18n::{tr, trf};

use crate::board::is_finished;

mod choice;
mod setting;

pub use choice::{
    ChoiceWords, Created, Destination, LostTask, Mode, ProjectRow, Shelf, Spot, any_open, created,
    destination, lost_task, opening_mode, opening_reader, project_rows, proposed, shelf_trouble,
    spot_to_keep, words,
};
pub use setting::{
    GlobalShortcut, KeyRegistry, Setting, SystemRefusal, Tone, refusal_text, setting,
};

#[cfg(test)]
mod choice_tests;
#[cfg(test)]
mod tests;

/// The task a note opens on: the first of these where work goes on, neither finished nor closed.
/// `None`: the human chooses it.
pub fn offered(
    tasks: &[BoardTask],
    wanted: impl IntoIterator<Item = Option<String>>,
) -> Option<&BoardTask> {
    let open = |id: &str| {
        let mut all = tasks.iter();
        all.find(|t| t.id.as_str() == id && t.closed_at.is_none() && !is_finished(t))
    };
    wanted.into_iter().flatten().find_map(|id| open(&id))
}

/// The key pressed with the modifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// Upper case.
    Letter(char),
    Digit(u8),
    Function(u8),
    Space,
}

impl Key {
    /// From the name of a key: "k", "7", "f5", "space".
    fn of(name: &str) -> Option<Self> {
        if name.eq_ignore_ascii_case("space") {
            return Some(Self::Space);
        }
        let mut letters = name.chars();
        let first = letters.next()?;
        let rest = letters.as_str();
        if rest.is_empty() {
            return if first.is_ascii_alphabetic() {
                Some(Self::Letter(first.to_ascii_uppercase()))
            } else {
                first.to_digit(10).map(|d| Self::Digit(d as u8))
            };
        }
        if first.eq_ignore_ascii_case(&'f') {
            let number: u8 = rest.parse().ok()?;
            return (1..=12).contains(&number).then_some(Self::Function(number));
        }
        None
    }

    fn name(self) -> String {
        match self {
            Self::Letter(c) => c.to_string(),
            Self::Digit(d) => d.to_string(),
            Self::Function(n) => format!("F{n}"),
            Self::Space => "Space".into(),
        }
    }
}

/// A set of keys that opens the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Combo {
    pub ctrl: bool,
    /// The Windows key, Command on macOS.
    pub meta: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: Key,
}

/// The modifiers held when a key was pressed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Held {
    pub ctrl: bool,
    pub meta: bool,
    pub alt: bool,
    pub shift: bool,
}

impl Combo {
    /// The keys a press stands for, when they may open the window: at least two modifiers or a
    /// function key, never Alt + N, which notes a point inside the app.
    pub fn from_press(held: Held, key: &str) -> Result<Self, Refusal> {
        let Held {
            ctrl,
            meta,
            alt,
            shift,
        } = held;
        let key = Key::of(key).ok_or(Refusal::Key)?;
        let combo = Self {
            ctrl,
            meta,
            alt,
            shift,
            key,
        };
        let only_alt = alt && !(ctrl || meta || shift);
        if only_alt && key == Key::Letter('N') {
            return Err(Refusal::AltN);
        }
        // Closes the window of the program in front.
        if only_alt && key == Key::Function(4) {
            return Err(Refusal::System);
        }
        let modifiers = [ctrl, meta, alt, shift].into_iter().filter(|m| *m).count();
        if modifiers < 2 && !matches!(key, Key::Function(_)) {
            return Err(Refusal::NeedsModifiers);
        }
        Ok(combo)
    }

    /// As the shortcuts of the app are written: "Ctrl+Cmd+Alt+Shift+K". What is stored.
    pub fn name(&self) -> String {
        self.words("Cmd", &self.key.name())
    }

    /// As it is shown. `mac`: whether the meta key is Command.
    pub fn label(&self, mac: bool) -> String {
        let meta = if mac { "Cmd" } else { "Win" };
        let key = match self.key {
            Key::Space => tr("ui.quick_note.keys.space"),
            key => key.name(),
        };
        self.words(meta, &key)
    }

    fn words(&self, meta: &str, key: &str) -> String {
        let held = [
            (self.ctrl, "Ctrl"),
            (self.meta, meta),
            (self.alt, "Alt"),
            (self.shift, "Shift"),
        ];
        let mut words: Vec<&str> = held.iter().filter(|h| h.0).map(|h| h.1).collect();
        words.push(key);
        words.join("+")
    }

    /// Reads what [`Combo::name`] wrote.
    pub fn parse(name: &str) -> Option<Self> {
        let mut words: Vec<&str> = name.split('+').collect();
        let key = words.pop()?;
        let held = |word: &str| words.contains(&word);
        let held = Held {
            ctrl: held("Ctrl"),
            meta: held("Cmd"),
            alt: held("Alt"),
            shift: held("Shift"),
        };
        Self::from_press(held, key).ok()
    }
}

/// Why keys do not open the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// Fewer than two modifiers, and no function key.
    NeedsModifiers,
    /// Notes a point inside the app.
    AltN,
    /// A key that cannot be used.
    Key,
    /// The system keeps these keys.
    System,
    /// They write a character with this keyboard (AltGr).
    TypesACharacter,
    /// Another shortcut of the app; its name.
    InApp(String),
    /// Another program has them. `kept`: the keys that still work.
    Taken { keys: String, kept: Option<String> },
    /// What the system said.
    Failed(String),
    /// No key can be taken outside the app on this system.
    Unavailable,
}

/// "{action} already uses these keys".
fn in_app(action: &str) -> String {
    trf("ui.quick_note.keys.in_app", &[("action", action.into())])
}
