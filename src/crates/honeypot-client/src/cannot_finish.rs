//! A launch the service refuses because a step of the recipe could never succeed (spec §7).

use honeypot_i18n::translate;
use serde_json::{Map, Value};

/// Which step, where, and what is missing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CannotFinish {
    pub step: String,
    pub repo: String,
    /// The reason, by its stable name (`no_remote`, `missing_program`…).
    pub missing: String,
    /// The site or the program the reason is about.
    pub name: String,
}

impl CannotFinish {
    /// Reads the fields that come with the code `cannot_finish`.
    pub(crate) fn read(code: &str, mut more: Map<String, Value>) -> Option<Self> {
        if code != "cannot_finish" {
            return None;
        }
        let mut text = |key: &str| match more.remove(key) {
            Some(Value::String(text)) => text,
            _ => String::new(),
        };
        Some(Self {
            step: text("step"),
            repo: text("repo"),
            missing: text("missing"),
            name: text("name"),
        })
    }

    pub fn text(&self) -> String {
        let key = format!("ui.cannot_finish.{}", self.missing);
        let args = [
            ("step", self.step.clone()),
            ("repo", self.repo.clone()),
            ("name", self.name.clone()),
        ];
        let text = translate(&key, &args);
        // A reason this app does not know (a newer service).
        if text == key {
            return translate("api.error.cannot_finish", &[]);
        }
        text
    }
}
