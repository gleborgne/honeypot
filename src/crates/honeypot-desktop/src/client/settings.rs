//! Machine settings (`GET/PUT /settings`) and the health of the harnesses
//! (`GET /harnesses?check=true`): the global settings screen and the notification switches.
//!
//! The settings file format is `honeypot_store::MachineSettings`, shared with the service.

use std::path::PathBuf;
use std::sync::Mutex;

use reqwest::Method;
use serde::Deserialize;

pub use honeypot_store::{HarnessLimits, MachineSettings, NotificationSettings};

use super::http::HttpClient;
use super::{ClientError, ClientResult};

/// Where the root folder of the running service comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RootSource {
    /// `--root` or `HONEYPOT_ROOT`: the settings cannot change it.
    Override,
    /// The machine settings.
    Settings,
}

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

// ---------------------------------------------------------------- mock (`--mock`)

/// The settings of the mock service, shared by every mock client of the process.
static MOCK: Mutex<Option<MachineSettings>> = Mutex::new(None);

fn mock_root() -> PathBuf {
    PathBuf::from(r"C:\Users\camille\HoneyPot")
}

pub(super) fn mock_settings() -> GlobalSettings {
    let mut saved = MOCK.lock().unwrap_or_else(|e| e.into_inner());
    let settings = saved
        .get_or_insert_with(|| MachineSettings {
            root: Some(mock_root()),
            harness_limits: HarnessLimits {
                total: Some(6),
                per_harness: [("claude".to_owned(), 4), ("codex".to_owned(), 3)].into(),
            },
            ..MachineSettings::default()
        })
        .clone();
    GlobalSettings {
        restart_required: settings.root.as_ref().is_some_and(|r| *r != mock_root()),
        settings,
        active_root: mock_root(),
        root_source: RootSource::Settings,
        data_dir: PathBuf::from(r"C:\Users\camille\AppData\Roaming\HoneyPot"),
    }
}

pub(super) fn mock_save(settings: MachineSettings) -> ClientResult<GlobalSettings> {
    settings.validate().map_err(|e| ClientError::Api {
        code: e.code().to_owned(),
        message: e.to_string(),
    })?;
    *MOCK.lock().unwrap_or_else(|e| e.into_inner()) = Some(settings);
    Ok(mock_settings())
}

pub(super) fn mock_health() -> Vec<HarnessHealth> {
    vec![
        HarnessHealth {
            harness: "claude".into(),
            program: "claude".into(),
            installed: true,
            path: Some(r"C:\Users\camille\.local\bin\claude.exe".into()),
            version: Some("2.1.4 (Claude Code)".into()),
            logged_in: Some(true),
        },
        HarnessHealth {
            harness: "codex".into(),
            program: "codex-acp".into(),
            installed: false,
            path: None,
            version: None,
            logged_in: Some(false),
        },
    ]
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

    #[test]
    fn the_mock_refuses_what_the_service_refuses() {
        let mut bad = mock_settings().settings;
        bad.language = Some("de".into());
        let Err(ClientError::Api { code, .. }) = mock_save(bad) else {
            panic!("accepted");
        };
        assert_eq!(code, "invalid_language");
    }
}
