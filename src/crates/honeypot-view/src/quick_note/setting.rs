//! The setting of the shortcut that works outside the app: what holds the keys, and what the page
//! of the shortcuts says about them.

use honeypot_i18n::{tr, trf};

use super::{Combo, Refusal, in_app};

/// Why the system did not take the keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SystemRefusal {
    /// Another program has them.
    Taken,
    /// They write a character with this keyboard.
    TypesACharacter,
    Failed(String),
}

/// What takes keys from the whole computer. A fake stands for it in the tests and in the demo
/// screens, which must not take any.
pub trait KeyRegistry {
    fn register(&mut self, combo: Combo) -> Result<(), SystemRefusal>;
    fn unregister(&mut self, combo: Combo);
}

/// The shortcut the human chose, and whether the system gave it to us.
pub struct GlobalShortcut {
    /// `None`: this system allows no such shortcut.
    registry: Option<Box<dyn KeyRegistry>>,
    saved: Option<Combo>,
    active: bool,
}

impl GlobalShortcut {
    /// Takes the saved keys again. They stay saved when another program has them now.
    pub fn new(mut registry: Option<Box<dyn KeyRegistry>>, saved: Option<Combo>) -> Self {
        let active = match (&mut registry, saved) {
            (Some(registry), Some(combo)) => registry.register(combo).is_ok(),
            _ => false,
        };
        Self {
            registry,
            saved,
            active,
        }
    }

    pub fn saved(&self) -> Option<Combo> {
        self.saved
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn is_available(&self) -> bool {
        self.registry.is_some()
    }

    /// The new keys are taken before the old ones are let go: a refusal leaves those in place.
    pub fn change(&mut self, combo: Combo, mac: bool) -> Result<(), Refusal> {
        let Some(registry) = &mut self.registry else {
            return Err(Refusal::Unavailable);
        };
        if self.active && self.saved == Some(combo) {
            return Ok(());
        }
        let kept = self.saved.filter(|_| self.active);
        registry.register(combo).map_err(|why| match why {
            SystemRefusal::Taken => Refusal::Taken {
                keys: combo.label(mac),
                kept: kept.map(|kept| kept.label(mac)),
            },
            SystemRefusal::TypesACharacter => Refusal::TypesACharacter,
            SystemRefusal::Failed(why) => Refusal::Failed(why),
        })?;
        if let Some(old) = kept {
            registry.unregister(old);
        }
        self.saved = Some(combo);
        self.active = true;
        Ok(())
    }

    /// No shortcut any more.
    pub fn disable(&mut self) {
        self.release();
        self.saved = None;
    }

    /// Lets the keys go, and keeps them for the next start.
    pub fn release(&mut self) {
        if let (Some(registry), Some(combo), true) = (&mut self.registry, self.saved, self.active) {
            registry.unregister(combo);
        }
        self.active = false;
    }
}

/// How a sentence under the setting is said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Warning,
    Error,
}

/// The part of the page of the shortcuts about the one that works outside the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setting {
    /// "Note a point from anywhere".
    pub title: String,
    pub help: String,
    /// The keys, "Off", or "Press the keys…".
    pub value: String,
    pub recording: bool,
    /// The keys can be changed on this system.
    pub enabled: bool,
    /// There are keys to take away.
    pub can_disable: bool,
    pub disable: String,
    pub note: Option<(Tone, String)>,
}

pub fn setting(
    shortcut: &GlobalShortcut,
    recording: bool,
    refused: Option<&Refusal>,
    mac: bool,
) -> Setting {
    let saved = shortcut.saved().map(|combo| combo.label(mac));
    let note = if !shortcut.is_available() {
        Some((Tone::Warning, refusal_text(&Refusal::Unavailable)))
    } else if let Some(refused) = refused {
        Some((Tone::Error, refusal_text(refused)))
    } else if recording {
        Some((Tone::Plain, tr("ui.quick_note.keys.rule")))
    } else {
        saved.as_ref().map(|keys| {
            if shortcut.is_active() {
                (Tone::Plain, tr("ui.quick_note.keys.active"))
            } else {
                let keys = [("keys", keys.clone())];
                (Tone::Warning, trf("ui.quick_note.keys.inactive", &keys))
            }
        })
    };
    let off = !shortcut.is_available() || saved.is_none();
    Setting {
        title: tr("ui.quick_note.title"),
        help: tr("ui.quick_note.keys.help"),
        value: match saved {
            _ if recording => tr("ui.keys.press"),
            Some(keys) if shortcut.is_available() => keys,
            _ => tr("ui.keys.off"),
        },
        recording,
        enabled: shortcut.is_available(),
        can_disable: !off,
        disable: tr("ui.keys.disable"),
        note,
    }
}

pub fn refusal_text(refused: &Refusal) -> String {
    let say = |key: &str| tr(key);
    match refused {
        Refusal::NeedsModifiers => say("ui.quick_note.keys.rule"),
        Refusal::AltN => say("ui.quick_note.keys.alt_n"),
        Refusal::Key => say("ui.quick_note.keys.key"),
        Refusal::System => say("ui.quick_note.keys.system"),
        Refusal::TypesACharacter => say("ui.quick_note.keys.character"),
        Refusal::InApp(action) => in_app(action),
        Refusal::Taken { keys, kept: None } => {
            trf("ui.quick_note.keys.taken", &[("keys", keys.clone())])
        }
        Refusal::Taken {
            keys,
            kept: Some(kept),
        } => trf(
            "ui.quick_note.keys.taken_kept",
            &[("keys", keys.clone()), ("kept", kept.clone())],
        ),
        Refusal::Failed(why) => trf("ui.quick_note.keys.failed", &[("reason", why.clone())]),
        Refusal::Unavailable => say("ui.quick_note.keys.unavailable"),
    }
}
