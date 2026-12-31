//! The settings of the machine.

use serde::{Deserialize, Serialize};

/// Where the root folder of the running service comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RootSource {
    /// `--root` or `HONEYPOT_ROOT`: the settings file cannot change it.
    Override,
    /// The machine settings file (`settings.json` in the data folder).
    Settings,
}
