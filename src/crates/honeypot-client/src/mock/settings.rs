//! The machine settings of the demo.

use std::path::PathBuf;
use std::sync::Mutex;

use crate::settings::{GlobalSettings, HarnessHealth, HarnessLimits, MachineSettings, RootSource};
use crate::{ClientError, ClientResult};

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
            program: "codex".into(),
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
    fn the_mock_refuses_what_the_service_refuses() {
        let mut bad = mock_settings().settings;
        bad.language = Some("de".into());
        let Err(ClientError::Api { code, .. }) = mock_save(bad) else {
            panic!("accepted");
        };
        assert_eq!(code, "invalid_language");
    }
}
