//! Machine settings: `<data folder>/settings.json`.
//!
//! They live in the data folder, not in the root folder, because they point to the root folder
//! (and the root folder may sit under OneDrive). The service reads them at startup and serves
//! them on `GET/PUT /api/v1/settings`; the desktop app reads them before the service runs
//! (onboarding) and writes the root folder it picked.
//!
//! The file is small and rewritten as a whole (temp file + rename): it is a settings file, not
//! a journal.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use honeypot_core::limits::DEFAULT_WARN_FROM;
use honeypot_core::roles::{RoleModels, TeamRole};
use honeypot_core::{DigestTime, HarnessKind, ProjectId, StallThresholds, TicketAccount};
use serde::{Deserialize, Serialize};

use crate::DataLayout;

/// Version of the file format. A change to the format bumps it and converts older files in
/// [`MachineSettings::load`].
pub const SETTINGS_VERSION: u32 = 1;

/// Languages the apps offer.
pub const LANGUAGES: [&str; 2] = ["fr", "en"];

/// Longest long-wait delay, in minutes (one day).
pub const MAX_LONG_WAIT_MINUTES: u32 = 24 * 60;

/// Desktop notifications (spec §13), one switch per kind of event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationSettings {
    /// An agent asks for a permission.
    pub approval: bool,
    /// An agent asks a question, or a failed step needs a decision.
    pub question: bool,
    /// A plan or a result waits for a review.
    pub review: bool,
    /// An execution ended (succeeded or failed).
    pub finished: bool,
    /// A stall alert appeared, or a decision waits for too long (spec §17).
    pub stalled: bool,
}

impl Default for NotificationSettings {
    fn default() -> Self {
        Self {
            approval: true,
            question: true,
            review: true,
            finished: true,
            stalled: true,
        }
    }
}

/// Longest no-progress delay, in minutes (one day).
pub const MAX_NO_PROGRESS_MINUTES: u32 = 24 * 60;
/// Largest repeated-error count.
pub const MAX_REPEATED_ERROR_COUNT: u32 = 100;
/// Longest human wait before a decision is overdue, in hours (one week).
pub const MAX_HUMAN_WAIT_HOURS: u32 = 7 * 24;

/// Thresholds of the stall rules (spec §17, "Règles de blocage"), independent of the
/// concierge. `enabled: false` turns off the alerts and the overdue flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StallAlertSettings {
    pub enabled: bool,
    /// No journal event for this many minutes on a working agent step.
    pub no_progress_minutes: u32,
    /// The same tool error this many times in a step.
    pub repeated_error_count: u32,
    /// Alert when a loop starts its last allowed iteration.
    pub loop_near_max: bool,
    /// Alert when an agent works and gets nowhere.
    pub goes_in_circles: bool,
    /// A decision waiting for longer than this is overdue.
    pub human_wait_hours: u32,
}

impl Default for StallAlertSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            no_progress_minutes: 20,
            repeated_error_count: 3,
            loop_near_max: true,
            goes_in_circles: true,
            human_wait_hours: 4,
        }
    }
}

impl StallAlertSettings {
    /// The thresholds of the rules, `None` when the alerts are off.
    pub fn thresholds(&self) -> Option<StallThresholds> {
        self.enabled.then_some(StallThresholds {
            no_progress_minutes: self.no_progress_minutes,
            repeated_error_count: self.repeated_error_count,
            loop_near_max: self.loop_near_max,
            goes_in_circles: self.goes_in_circles,
            ..StallThresholds::default()
        })
    }

    fn validate(&self) -> Result<(), SettingsError> {
        let field = |name: &str| Err(SettingsError::StallAlerts(name.to_owned()));
        if !(1..=MAX_NO_PROGRESS_MINUTES).contains(&self.no_progress_minutes) {
            return field("no_progress_minutes");
        }
        if !(2..=MAX_REPEATED_ERROR_COUNT).contains(&self.repeated_error_count) {
            return field("repeated_error_count");
        }
        if !(1..=MAX_HUMAN_WAIT_HOURS).contains(&self.human_wait_hours) {
            return field("human_wait_hours");
        }
        Ok(())
    }
}

/// Largest daily wake-up budget of the concierge.
pub const MAX_CONCIERGE_WAKEUPS_PER_DAY: u32 = 500;
/// Largest daily budget of the concierges of the tasks.
pub const MAX_CONCIERGE_TASK_WAKEUPS_PER_DAY: u32 = 5000;
/// Longest concierge wake-up, in minutes.
pub const MAX_CONCIERGE_WAKE_MINUTES: u32 = 60;

/// The concierge (spec §17). It also needs a valid `agents/concierge.yaml` to run; turning
/// it off keeps that file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ConciergeSettings {
    pub enabled: bool,
    /// Local time of the daily digest, `HH:MM`.
    pub digest_time: String,
    /// Digest wake-ups.
    pub max_wakeups_per_day: u32,
    /// Wake-ups of the concierges of the tasks, all tasks together. 0: tasks have none.
    pub max_task_wakeups_per_day: u32,
    /// A wake-up longer than this is stopped and recorded as failed.
    pub max_wake_minutes: u32,
}

impl Default for ConciergeSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            digest_time: "09:00".to_owned(),
            max_wakeups_per_day: 20,
            max_task_wakeups_per_day: 200,
            max_wake_minutes: 5,
        }
    }
}

impl ConciergeSettings {
    /// The digest time, `None` when it is not `HH:MM`.
    pub fn digest_time(&self) -> Option<DigestTime> {
        self.digest_time.parse().ok()
    }

    fn validate(&self) -> Result<(), SettingsError> {
        let field = |name: &str| Err(SettingsError::Concierge(name.to_owned()));
        if self.digest_time().is_none() {
            return field("digest_time");
        }
        if !(1..=MAX_CONCIERGE_WAKEUPS_PER_DAY).contains(&self.max_wakeups_per_day) {
            return field("max_wakeups_per_day");
        }
        if self.max_task_wakeups_per_day > MAX_CONCIERGE_TASK_WAKEUPS_PER_DAY {
            return field("max_task_wakeups_per_day");
        }
        if !(1..=MAX_CONCIERGE_WAKE_MINUTES).contains(&self.max_wake_minutes) {
            return field("max_wake_minutes");
        }
        Ok(())
    }
}

/// Limits of the global scheduler (spec §3). Missing = no limit.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HarnessLimits {
    /// Working agents at the same time, all harnesses together (RAM / CPU).
    pub total: Option<u32>,
    /// Working agents per harness, by quota key: `claude`, `codex`, or `claude/<account>`.
    pub per_harness: BTreeMap<String, u32>,
}

/// The phones (`docs/MOBILE-BUILD.md`): how they may reach the service. Everything is off until
/// the human turns it on. Written by `PUT /mobile` only.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MobileSettings {
    /// Over HTTPS, through the Tailscale network of the human.
    pub tailscale: bool,
    /// Over plain HTTP, on the local network.
    pub lan: bool,
}

/// Everything in `settings.json`. Unknown fields are ignored (a newer app may add some).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MachineSettings {
    pub version: u32,
    /// HoneyPot root folder. `--root` and `HONEYPOT_ROOT` win over it.
    pub root: Option<PathBuf>,
    /// Language of the apps (`fr`, `en`); `None` = the system language.
    pub language: Option<String>,
    pub notifications: NotificationSettings,
    pub harness_limits: HarnessLimits,
    /// After this many minutes waiting on a human, an agent's process is stopped to free
    /// memory, and resumed when the human answers (spec §3). `None` = never.
    pub long_wait_minutes: Option<u32>,
    /// Thresholds of the stall alerts (spec §17).
    pub stall_alerts: StallAlertSettings,
    /// The concierge and its daily digest (spec §17).
    pub concierge: ConciergeSettings,
    /// The phones.
    pub mobile: MobileSettings,
    /// Share used of a subscription limit from which the app warns, in percent (spec §14).
    pub limits_warn_from: u8,
    /// What each role of a team runs on (spec §4). Only `PUT /roles/{role}` changes it.
    pub roles: RoleModels,
    /// The projects whose last launch asked for a review by an agent (spec §8): what the next
    /// one offers. Only a launch changes it.
    pub agent_review: BTreeSet<ProjectId>,
    /// Work stopped by an empty quota starts again by itself once the quota is back (spec §14).
    /// Only `PUT /settings/resume-on-reset` changes it.
    pub resume_on_reset: bool,
    /// The places the tickets are read from (spec §8), without any secret. Only the routes of
    /// `/tickets/accounts` change them.
    pub ticket_accounts: Vec<TicketAccount>,
    /// The addresses the human removed: the repositories of the projects do not bring them back.
    pub hidden_ticket_accounts: Vec<String>,
}

impl Default for MachineSettings {
    fn default() -> Self {
        Self {
            version: SETTINGS_VERSION,
            root: None,
            language: None,
            notifications: NotificationSettings::default(),
            harness_limits: HarnessLimits::default(),
            long_wait_minutes: Some(15),
            stall_alerts: StallAlertSettings::default(),
            concierge: ConciergeSettings::default(),
            mobile: MobileSettings::default(),
            limits_warn_from: DEFAULT_WARN_FROM,
            roles: RoleModels::default(),
            agent_review: BTreeSet::new(),
            resume_on_reset: true,
            ticket_accounts: Vec::new(),
            hidden_ticket_accounts: Vec::new(),
        }
    }
}

/// Why settings cannot be read, written or accepted. [`SettingsError::code`] is stable (API).
#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error("cannot read {path}: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{path} is not a valid settings file: {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("cannot write {path}: {source}")]
    Write {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("unknown language `{0}` (expected fr or en)")]
    Language(String),
    #[error("unknown harness `{0}`")]
    Harness(String),
    #[error("a limit must be at least 1 (`{0}`)")]
    Limit(String),
    #[error("the long-wait delay must be between 1 and {MAX_LONG_WAIT_MINUTES} minutes")]
    LongWait,
    #[error("the root folder must be an absolute path")]
    RootNotAbsolute,
    #[error("invalid stall alert threshold `{0}`")]
    StallAlerts(String),
    #[error("invalid concierge setting `{0}`")]
    Concierge(String),
    #[error("the subscription warning must start between 1 and 100 percent")]
    LimitsWarnFrom,
    #[error("the role {0:?} cannot run on this")]
    Role(TeamRole),
}

impl SettingsError {
    /// Stable code of a validation error, for the API and the clients' catalogs.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Read { .. } | Self::Parse { .. } | Self::Write { .. } => "settings_io",
            Self::Language(_) => "invalid_language",
            Self::Harness(_) => "unknown_limit_harness",
            Self::Limit(_) => "invalid_limit",
            Self::LongWait => "invalid_long_wait",
            Self::RootNotAbsolute => "invalid_root",
            Self::StallAlerts(_) => "invalid_stall_alerts",
            Self::Concierge(_) => "invalid_concierge_settings",
            Self::LimitsWarnFrom => "invalid_limits_warn_from",
            Self::Role(_) => "invalid_role_model",
        }
    }
}

impl DataLayout {
    /// The machine settings file.
    pub fn settings_file(&self) -> PathBuf {
        self.root().join("settings.json")
    }

    /// Log of the service started by the desktop app.
    pub fn service_log(&self) -> PathBuf {
        self.root().join("logs").join("service.log")
    }
}

impl MachineSettings {
    /// Reads the settings of a data folder; a missing file gives the defaults.
    pub fn load(layout: &DataLayout) -> Result<Self, SettingsError> {
        Self::load_file(&layout.settings_file())
    }

    pub fn load_file(path: &Path) -> Result<Self, SettingsError> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(source) => {
                return Err(SettingsError::Read {
                    path: path.to_path_buf(),
                    source,
                });
            }
        };
        let mut settings: Self =
            serde_json::from_str(&text).map_err(|source| SettingsError::Parse {
                path: path.to_path_buf(),
                source,
            })?;
        // Version 1 is the first format: nothing to convert yet.
        settings.version = SETTINGS_VERSION;
        Ok(settings)
    }

    /// Checks then writes the settings (temp file + rename, so a crash never leaves half a
    /// file).
    pub fn save(&self, layout: &DataLayout) -> Result<(), SettingsError> {
        self.validate()?;
        let path = layout.settings_file();
        let write = |source| SettingsError::Write {
            path: path.clone(),
            source,
        };
        crate::write_json(&path, self).map_err(write)
    }

    /// Rejects values the apps cannot use.
    pub fn validate(&self) -> Result<(), SettingsError> {
        if let Some(language) = &self.language
            && !LANGUAGES.contains(&language.as_str())
        {
            return Err(SettingsError::Language(language.clone()));
        }
        if let Some(root) = &self.root
            && !root.is_absolute()
        {
            return Err(SettingsError::RootNotAbsolute);
        }
        if self.harness_limits.total == Some(0) {
            return Err(SettingsError::Limit("total".to_owned()));
        }
        for (key, limit) in &self.harness_limits.per_harness {
            parse_quota_key(key).ok_or_else(|| SettingsError::Harness(key.clone()))?;
            if *limit == 0 {
                return Err(SettingsError::Limit(key.clone()));
            }
        }
        if let Some(minutes) = self.long_wait_minutes
            && !(1..=MAX_LONG_WAIT_MINUTES).contains(&minutes)
        {
            return Err(SettingsError::LongWait);
        }
        if !(1..=100).contains(&self.limits_warn_from) {
            return Err(SettingsError::LimitsWarnFrom);
        }
        for role in TeamRole::ALL {
            if self.roles.get(role).is_some_and(|c| !c.suits(role)) {
                return Err(SettingsError::Role(role));
            }
        }
        self.stall_alerts.validate()?;
        self.concierge.validate()
    }

    /// The long-wait delay as a duration.
    pub fn long_wait(&self) -> Option<Duration> {
        self.long_wait_minutes
            .map(|m| Duration::from_secs(u64::from(m) * 60))
    }
}

/// `claude` or `claude/<account>` → the harness and the optional account.
pub fn parse_quota_key(key: &str) -> Option<(HarnessKind, Option<String>)> {
    let (harness, account) = match key.split_once('/') {
        Some((harness, account)) if !account.trim().is_empty() => {
            (harness, Some(account.to_owned()))
        }
        Some(_) => return None,
        None => (key, None),
    };
    let harness: HarnessKind = serde_json::from_value(serde_json::json!(harness)).ok()?;
    Some((harness, account))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_file_gives_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let layout = DataLayout::new(dir.path());
        let settings = MachineSettings::load(&layout).unwrap();
        assert_eq!(settings, MachineSettings::default());
        assert!(settings.notifications.finished);
        assert_eq!(settings.long_wait_minutes, Some(15));
    }

    #[test]
    fn save_then_load_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let layout = DataLayout::new(dir.path().join("data"));
        let mut settings = MachineSettings {
            root: Some(dir.path().join("root")),
            language: Some("fr".into()),
            long_wait_minutes: None,
            ..MachineSettings::default()
        };
        settings.notifications.review = false;
        settings.harness_limits.total = Some(6);
        settings
            .harness_limits
            .per_harness
            .insert("claude".into(), 4);
        settings
            .harness_limits
            .per_harness
            .insert("codex/work".into(), 2);
        settings.save(&layout).unwrap();
        assert_eq!(MachineSettings::load(&layout).unwrap(), settings);
        assert!(!layout.settings_file().with_extension("json.tmp").exists());
    }

    #[test]
    fn partial_and_unknown_fields_are_accepted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(
            &path,
            r#"{"language":"en","later":1,"notifications":{"review":false}}"#,
        )
        .unwrap();
        let settings = MachineSettings::load_file(&path).unwrap();
        assert_eq!(settings.language.as_deref(), Some("en"));
        assert!(!settings.notifications.review);
        assert!(settings.notifications.approval);
        // A file written before the stall alerts: their defaults.
        assert!(settings.notifications.stalled);
        assert_eq!(settings.stall_alerts, StallAlertSettings::default());
        std::fs::write(
            &path,
            r#"{"stall_alerts":{"enabled":false,"no_progress_minutes":45}}"#,
        )
        .unwrap();
        let settings = MachineSettings::load_file(&path).unwrap();
        assert!(!settings.stall_alerts.enabled);
        assert_eq!(settings.stall_alerts.no_progress_minutes, 45);
        assert_eq!(settings.stall_alerts.human_wait_hours, 4);
        // A file written before the concierge: its defaults; a partial block keeps the rest.
        assert_eq!(settings.concierge, ConciergeSettings::default());
        assert!(settings.concierge.enabled);
        assert_eq!(settings.concierge.digest_time, "09:00");
        std::fs::write(&path, r#"{"concierge":{"enabled":false}}"#).unwrap();
        let settings = MachineSettings::load_file(&path).unwrap();
        assert!(!settings.concierge.enabled);
        assert_eq!(settings.concierge.max_wakeups_per_day, 20);
        assert_eq!(settings.concierge.max_wake_minutes, 5);
    }

    #[test]
    fn phones_are_off_until_the_human_turns_them_on() {
        let off = MobileSettings {
            tailscale: false,
            lan: false,
        };
        assert_eq!(MachineSettings::default().mobile, off);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        // A file written before the phones, then a partial block.
        std::fs::write(&path, r#"{"language":"en"}"#).unwrap();
        assert_eq!(MachineSettings::load_file(&path).unwrap().mobile, off);
        std::fs::write(&path, r#"{"mobile":{"lan":true}}"#).unwrap();
        let mobile = MachineSettings::load_file(&path).unwrap().mobile;
        assert!(mobile.lan && !mobile.tailscale);
    }

    #[test]
    fn a_broken_file_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, "{").unwrap();
        assert!(matches!(
            MachineSettings::load_file(&path),
            Err(SettingsError::Parse { .. })
        ));
    }

    #[test]
    fn invalid_values_are_rejected_with_a_code() {
        let check = |change: &dyn Fn(&mut MachineSettings)| {
            let mut settings = MachineSettings::default();
            change(&mut settings);
            settings.validate().map_err(|e| e.code())
        };
        assert_eq!(check(&|_| {}), Ok(()));
        assert_eq!(
            check(&|s| s.language = Some("de".into())),
            Err("invalid_language")
        );
        assert_eq!(
            check(&|s| s.harness_limits.total = Some(0)),
            Err("invalid_limit")
        );
        assert_eq!(
            check(&|s| {
                s.harness_limits.per_harness.insert("gpt".into(), 1);
            }),
            Err("unknown_limit_harness")
        );
        assert_eq!(
            check(&|s| s.long_wait_minutes = Some(0)),
            Err("invalid_long_wait")
        );
        assert_eq!(
            check(&|s| s.root = Some(PathBuf::from("relative"))),
            Err("invalid_root")
        );
        let changes: [fn(&mut MachineSettings); 6] = [
            |s| s.stall_alerts.no_progress_minutes = 0,
            |s| s.stall_alerts.no_progress_minutes = MAX_NO_PROGRESS_MINUTES + 1,
            |s| s.stall_alerts.repeated_error_count = 1,
            |s| s.stall_alerts.repeated_error_count = MAX_REPEATED_ERROR_COUNT + 1,
            |s| s.stall_alerts.human_wait_hours = 0,
            |s| s.stall_alerts.human_wait_hours = MAX_HUMAN_WAIT_HOURS + 1,
        ];
        for change in changes {
            assert_eq!(check(&change), Err("invalid_stall_alerts"));
        }
        let changes: [fn(&mut MachineSettings); 6] = [
            |s| s.concierge.digest_time = "9h".into(),
            |s| s.concierge.digest_time = "24:00".into(),
            |s| s.concierge.max_wakeups_per_day = 0,
            |s| s.concierge.max_wakeups_per_day = MAX_CONCIERGE_WAKEUPS_PER_DAY + 1,
            |s| s.concierge.max_wake_minutes = 0,
            |s| s.concierge.max_wake_minutes = MAX_CONCIERGE_WAKE_MINUTES + 1,
        ];
        for change in changes {
            assert_eq!(check(&change), Err("invalid_concierge_settings"));
        }
        assert_eq!(check(&|s| s.concierge.digest_time = "23:59".into()), Ok(()));
        // Turned off: no thresholds, so no rule fires.
        let off = StallAlertSettings {
            enabled: false,
            ..StallAlertSettings::default()
        };
        assert_eq!(off.thresholds(), None);
        assert_eq!(
            StallAlertSettings::default().thresholds(),
            Some(StallThresholds::default())
        );
    }

    #[test]
    fn quota_keys() {
        assert_eq!(parse_quota_key("claude"), Some((HarnessKind::Claude, None)));
        assert_eq!(
            parse_quota_key("codex/work"),
            Some((HarnessKind::Codex, Some("work".into())))
        );
        assert_eq!(parse_quota_key("codex/"), None);
        assert_eq!(parse_quota_key("nope"), None);
    }
}
