//! Machine settings (`GET/PUT /settings`) and the health of the harnesses
//! (`GET /harnesses?check=true`): the global settings screen and the notification switches.
//!
//! The settings file format is `honeypot_store::MachineSettings`, shared with the service.

use std::path::PathBuf;

use reqwest::Method;
use serde::Deserialize;

pub use honeypot_api::settings::RootSource;
pub use honeypot_store::{HarnessLimits, MachineSettings, NotificationSettings};

use super::http::HttpClient;
use super::{ClientError, ClientResult};

/// The machine settings and what the service loaded.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct GlobalSettings {
    pub settings: MachineSettings,
    /// The root folder the service runs on.
    pub active_root: PathBuf,
    pub root_source: RootSource,
    pub data_dir: PathBuf,
    /// The saved root folder is not the loaded one: the service must restart.
    pub restart_required: bool,
}

/// Whether a harness can run on this machine (no LLM call).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct HarnessHealth {
    /// `claude`, `codex`.
    pub harness: String,
    /// The command HoneyPot launches.
    pub program: String,
    pub installed: bool,
    pub path: Option<PathBuf>,
    pub version: Option<String>,
    /// `None`: cannot tell (credentials kept by the OS).
    pub logged_in: Option<bool>,
}

#[derive(Deserialize)]
struct HarnessesWithHealth {
    #[serde(default)]
    health: Vec<HarnessHealth>,
}

impl HttpClient {
    pub(super) fn get_global_settings(&self) -> ClientResult<GlobalSettings> {
        self.get("/settings")
    }

    pub(super) fn put_global_settings(
        &self,
        settings: &MachineSettings,
    ) -> ClientResult<GlobalSettings> {
        let body =
            serde_json::to_value(settings).map_err(|e| ClientError::BadResponse(e.to_string()))?;
        let text = self.send(Method::PUT, "/settings", Some(&body))?;
        serde_json::from_str(&text).map_err(|e| ClientError::BadResponse(e.to_string()))
    }

    pub(super) fn get_harness_health(&self) -> ClientResult<Vec<HarnessHealth>> {
        let answer: HarnessesWithHealth = self.get("/harnesses?check=true")?;
        Ok(answer.health)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_view_of_the_service_reads() {
        let json = r#"{
            "settings": {"version": 1, "root": "D:/hp", "language": "fr",
                "notifications": {"approval": true, "question": false, "review": true, "finished": true},
                "harness_limits": {"total": 4, "per_harness": {"claude": 2}},
                "long_wait_minutes": 15},
            "active_root": "D:/hp", "root_source": "settings",
            "data_dir": "C:/data", "restart_required": false
        }"#;
        let view: GlobalSettings = serde_json::from_str(json).unwrap();
        assert_eq!(view.root_source, RootSource::Settings);
        assert!(!view.settings.notifications.question);
        assert_eq!(view.settings.harness_limits.per_harness["claude"], 2);
    }
}
