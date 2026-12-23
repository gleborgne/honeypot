//! The effort level of an agent: a word of its harness.

use std::borrow::Cow;
use std::fmt;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};

/// How long the model thinks: `low`, `high`, `xhigh`… Each harness and each model has its own
/// levels, so any lowercase word is accepted here; the harness has the last word.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Effort(String);

/// The text is not an effort level.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid effort `{0}`: expected one lowercase word, such as low, medium or high")]
pub struct InvalidEffort(String);

impl Effort {
    pub fn new(name: &str) -> Result<Self, InvalidEffort> {
        let valid = name.starts_with(|c: char| c.is_ascii_lowercase())
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
        if valid {
            Ok(Self(name.to_owned()))
        } else {
            Err(InvalidEffort(name.to_owned()))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Effort {
    type Error = InvalidEffort;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        Self::new(&name)
    }
}

impl From<Effort> for String {
    fn from(effort: Effort) -> Self {
        effort.0
    }
}

impl fmt::Display for Effort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl JsonSchema for Effort {
    fn schema_name() -> Cow<'static, str> {
        "Effort".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "description": "How long the model thinks, in the words of the harness. The levels depend on the harness and on the model.",
            "type": "string",
            "pattern": "^[a-z][a-z0-9_-]*$",
            "examples": ["low", "medium", "high", "xhigh", "max"]
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn any_level_of_a_harness_is_accepted_and_kept() {
        for name in ["low", "max", "xhigh", "ultra", "level-2"] {
            let effort: Effort = serde_yaml_ng::from_str(name).unwrap();
            assert_eq!(effort.as_str(), name);
            assert_eq!(serde_json::to_value(&effort).unwrap(), name);
        }
    }

    #[test]
    fn what_is_not_one_lowercase_word_is_refused() {
        for name in ["", "High", "very high", "-x", "é", "a\nb"] {
            assert!(Effort::new(name).is_err(), "{name:?}");
        }
        assert!(serde_yaml_ng::from_str::<Effort>("Very High").is_err());
    }
}
