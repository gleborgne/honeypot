//! The concierge (spec §17): the daily digest shown on the Board, its agent file
//! (`agents/concierge.yaml`) and its machine settings (`settings.json`, block `concierge`).
//!
//! Routes: `GET /concierge` (an older service answers 404: the concierge is unavailable and the
//! UI hides everything about it), `POST /concierge/digest`, `POST` and `PUT /concierge/agent`.
//! The settings travel with `GET/PUT /settings`; they are read and written as raw JSON here, so
//! the other keys of the file are never touched by this page.

use std::path::PathBuf;

use honeypot_core::concierge::WakeSpending;
use jiff::Timestamp;
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::config::ConfigDiagnostic;
use super::http::HttpClient;
use super::{ClientError, ClientResult, api};

/// Highest number of wake-ups per day the service accepts.
pub const MAX_WAKEUPS_PER_DAY: u32 = 500;
pub const MAX_TASK_WAKEUPS_PER_DAY: u32 = 5000;
/// Highest length of a wake-up, in minutes.
pub const MAX_WAKE_MINUTES: u32 = 60;

/// What the concierge is doing (`status` of `GET /concierge`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConciergeStatus {
    Idle,
    Running,
    Disabled,
    BudgetExhausted,
    QuotaPaused,
    Failed,
    /// A state a newer service invented: shown as "unknown", never an error.
    Unknown,
}

impl ConciergeStatus {
    pub fn parse(text: &str) -> Self {
        match text {
            "idle" => Self::Idle,
            "running" => Self::Running,
            "disabled" => Self::Disabled,
            "budget_exhausted" => Self::BudgetExhausted,
            "quota_paused" => Self::QuotaPaused,
            "failed" => Self::Failed,
            _ => Self::Unknown,
        }
    }

    /// The catalogue key of the state's name.
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Idle => "ui.concierge.status.idle",
            Self::Running => "ui.concierge.status.running",
            Self::Disabled => "ui.concierge.status.disabled",
            Self::BudgetExhausted => "ui.concierge.status.budget_exhausted",
            Self::QuotaPaused => "ui.concierge.status.quota_paused",
            Self::Failed => "ui.concierge.status.failed",
            Self::Unknown => "ui.concierge.status.unknown",
        }
    }
}

/// The agent file: only what the page edits.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ConciergeAgent {
    pub harness: String,
    #[serde(default)]
    pub model: Option<String>,
    /// A level of the harness: `low`, `high`, `xhigh`…
    #[serde(default)]
    pub effort: Option<String>,
    /// The name of another agent.
    #[serde(default)]
    pub fallback: Option<String>,
}

/// A published digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Digest {
    /// Markdown.
    pub text: String,
    pub published_at: Timestamp,
    pub covers_since: Option<Timestamp>,
    pub harness: Option<String>,
    pub model: Option<String>,
}

/// What the wake-ups of the day used.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct SpentToday {
    pub digest: WakeSpending,
    pub tasks: WakeSpending,
}

/// `GET /concierge`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConciergeView {
    pub enabled: bool,
    pub agent_exists: bool,
    pub agent_path: Option<PathBuf>,
    /// What it runs on. Without a file, what HoneyPot chose by itself.
    pub agent: Option<ConciergeAgent>,
    /// The YAML of the agent file does not validate (the message, already translated).
    pub agent_error: Option<String>,
    pub status: ConciergeStatus,
    pub status_reason: Option<String>,
    pub wakeups_today: u32,
    pub max_wakeups_per_day: u32,
    /// The same two numbers for the concierges of the tasks.
    pub task_wakeups_today: u32,
    pub max_task_wakeups_per_day: u32,
    pub spent_today: SpentToday,
    pub next_digest_at: Option<Timestamp>,
    pub last_digest: Option<Digest>,
}

#[derive(Deserialize)]
struct RawDigest {
    text: String,
    published_at: String,
    #[serde(default)]
    covers_since: Option<String>,
    #[serde(default)]
    harness: Option<String>,
    #[serde(default)]
    model: Option<String>,
}

#[derive(Deserialize)]
struct RawView {
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    agent_exists: bool,
    #[serde(default)]
    agent_path: Option<PathBuf>,
    #[serde(default)]
    agent: Option<ConciergeAgent>,
    #[serde(default)]
    agent_error: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    status_reason: Option<String>,
    #[serde(default)]
    wakeups_today: u32,
    #[serde(default)]
    max_wakeups_per_day: u32,
    #[serde(default)]
    task_wakeups_today: u32,
    #[serde(default)]
    max_task_wakeups_per_day: u32,
    #[serde(default)]
    spent_today: SpentToday,
    #[serde(default)]
    next_digest_at: Option<String>,
    #[serde(default)]
    last_digest: Option<RawDigest>,
}

/// Reads the answer of `GET /concierge`. Tolerant: a missing field takes a neutral value, an
/// unknown status is [`ConciergeStatus::Unknown`], a digest whose date cannot be read is left
/// out (the page then shows "no digest yet").
pub fn parse_view(text: &str) -> ClientResult<ConciergeView> {
    let raw: RawView =
        serde_json::from_str(text).map_err(|e| ClientError::BadResponse(e.to_string()))?;
    let time = |t: &Option<String>| t.as_deref().and_then(|t| t.parse::<Timestamp>().ok());
    let last_digest = raw.last_digest.and_then(|d| {
        Some(Digest {
            published_at: d.published_at.parse().ok()?,
            covers_since: time(&d.covers_since),
            text: d.text,
            harness: d.harness,
            model: d.model,
        })
    });
    Ok(ConciergeView {
        enabled: raw.enabled,
        agent_exists: raw.agent_exists,
        agent_path: raw.agent_path,
        agent: raw.agent,
        agent_error: raw.agent_error.filter(|e| !e.trim().is_empty()),
        status: raw
            .status
            .as_deref()
            .map_or(ConciergeStatus::Unknown, ConciergeStatus::parse),
        status_reason: raw.status_reason.filter(|r| !r.trim().is_empty()),
        wakeups_today: raw.wakeups_today,
        max_wakeups_per_day: raw.max_wakeups_per_day,
        task_wakeups_today: raw.task_wakeups_today,
        max_task_wakeups_per_day: raw.max_task_wakeups_per_day,
        spent_today: raw.spent_today,
        next_digest_at: time(&raw.next_digest_at),
        last_digest,
    })
}

/// The machine settings of the concierge (block `concierge` of `GET/PUT /settings`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ConciergeSettings {
    pub enabled: bool,
    /// `HH:MM`, local time.
    pub digest_time: String,
    pub max_wakeups_per_day: u32,
    pub max_task_wakeups_per_day: u32,
    pub max_wake_minutes: u32,
}

impl Default for ConciergeSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            digest_time: "09:00".into(),
            max_wakeups_per_day: 20,
            max_task_wakeups_per_day: 200,
            max_wake_minutes: 5,
        }
    }
}

impl ConciergeSettings {
    /// The error code of the service (`invalid_concierge_settings`) when a field is out of
    /// range; the mock enforces the same limits.
    pub fn validate(&self) -> Result<(), &'static str> {
        let ok = normalize_digest_time(&self.digest_time).is_some()
            && (1..=MAX_WAKEUPS_PER_DAY).contains(&self.max_wakeups_per_day)
            && self.max_task_wakeups_per_day <= MAX_TASK_WAKEUPS_PER_DAY
            && (1..=MAX_WAKE_MINUTES).contains(&self.max_wake_minutes);
        if ok {
            Ok(())
        } else {
            Err("invalid_concierge_settings")
        }
    }
}

/// `9:05` or `09:05` as `09:05`; `None` for anything that is not a time of day.
pub fn normalize_digest_time(text: &str) -> Option<String> {
    let (hours, minutes) = text.trim().split_once(':')?;
    let digits = |s: &str, len: std::ops::RangeInclusive<usize>| {
        len.contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
    };
    if !digits(hours, 1..=2) || !digits(minutes, 2..=2) {
        return None;
    }
    let (h, m): (u32, u32) = (hours.parse().ok()?, minutes.parse().ok()?);
    (h < 24 && m < 60).then(|| format!("{h:02}:{m:02}"))
}

/// What `POST /concierge/agent` needs to create the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentDraft {
    pub harness: String,
    pub model: Option<String>,
    pub effort: Option<String>,
}

impl AgentDraft {
    pub fn to_json(&self) -> Value {
        let mut body = json!({ "harness": self.harness });
        if let Some(model) = self.model.as_ref().filter(|m| !m.trim().is_empty()) {
            body["model"] = json!(model.trim());
        }
        if let Some(effort) = &self.effort {
            body["effort"] = json!(effort);
        }
        body
    }
}

/// What `PUT /concierge/agent` changes: only the fields that are `Some`. The inner `None` clears
/// the field (`null`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentPatch {
    pub harness: Option<String>,
    pub model: Option<Option<String>>,
    pub effort: Option<Option<String>>,
    pub fallback: Option<Option<String>>,
}

impl AgentPatch {
    pub fn harness(harness: &str) -> Self {
        Self {
            harness: Some(harness.to_owned()),
            ..Self::default()
        }
    }

    /// `None` or an empty text clears the model.
    pub fn model(model: &str) -> Self {
        let model = model.trim();
        Self {
            model: Some((!model.is_empty()).then(|| model.to_owned())),
            ..Self::default()
        }
    }

    pub fn effort(effort: Option<&str>) -> Self {
        Self {
            effort: Some(effort.map(str::to_owned)),
            ..Self::default()
        }
    }

    pub fn fallback(fallback: Option<&str>) -> Self {
        Self {
            fallback: Some(fallback.map(str::to_owned)),
            ..Self::default()
        }
    }

    pub fn to_json(&self) -> Value {
        let mut body = serde_json::Map::new();
        if let Some(harness) = &self.harness {
            body.insert("harness".into(), json!(harness));
        }
        if let Some(model) = &self.model {
            body.insert("model".into(), json!(model));
        }
        if let Some(effort) = &self.effort {
            body.insert("effort".into(), json!(effort));
        }
        if let Some(fallback) = &self.fallback {
            body.insert("fallback".into(), json!(fallback));
        }
        Value::Object(body)
    }
}

/// The answer to a write of the agent file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConciergeWrite {
    Saved,
    /// The file changed since the page read it. Nothing was written.
    Conflict,
    /// The file would not validate (the diagnostics, translated). Nothing was written.
    Invalid(Vec<ConfigDiagnostic>),
}

/// Reads the answer to a write: saved, conflict, invalid, or an error.
fn write_outcome((status, text): (u16, String)) -> ClientResult<ConciergeWrite> {
    if (200..300).contains(&status) {
        return Ok(ConciergeWrite::Saved);
    }
    let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let error = &body["error"];
    match error["code"].as_str() {
        Some("config_conflict") => Ok(ConciergeWrite::Conflict),
        Some("invalid_config") => Ok(ConciergeWrite::Invalid(
            serde_json::from_value(error["diagnostics"].clone()).unwrap_or_default(),
        )),
        _ => Err(api::error_from(status, &text)),
    }
}

impl HttpClient {
    /// `None`: the service has no concierge route (an older version).
    pub(super) fn get_concierge(&self) -> ClientResult<Option<ConciergeView>> {
        let (status, text) = self.send_raw(Method::GET, "/concierge", None)?;
        match status {
            404 => Ok(None),
            200..=299 => parse_view(&text).map(Some),
            _ => Err(api::error_from(status, &text)),
        }
    }

    pub(super) fn post_digest(&self) -> ClientResult<()> {
        let (status, text) = self.send_raw(Method::POST, "/concierge/digest", Some(&json!({})))?;
        if (200..300).contains(&status) {
            Ok(())
        } else {
            Err(api::error_from(status, &text))
        }
    }

    pub(super) fn post_concierge_agent(&self, draft: &AgentDraft) -> ClientResult<ConciergeWrite> {
        write_outcome(self.send_raw(Method::POST, "/concierge/agent", Some(&draft.to_json()))?)
    }

    pub(super) fn put_concierge_agent(&self, patch: &AgentPatch) -> ClientResult<ConciergeWrite> {
        write_outcome(self.send_raw(Method::PUT, "/concierge/agent", Some(&patch.to_json()))?)
    }

    pub(super) fn get_concierge_settings(&self) -> ClientResult<ConciergeSettings> {
        let all: Value = self.get("/settings")?;
        Ok(settings_of(&all["settings"]))
    }

    /// Writes the concierge block into the saved settings and puts the whole file back: every
    /// other key travels as the service sent it.
    pub(super) fn put_concierge_settings(
        &self,
        concierge: &ConciergeSettings,
    ) -> ClientResult<ConciergeSettings> {
        let all: Value = self.get("/settings")?;
        let mut settings = all["settings"].clone();
        if !settings.is_object() {
            return Err(ClientError::BadResponse("settings".into()));
        }
        settings["concierge"] =
            serde_json::to_value(concierge).map_err(|e| ClientError::BadResponse(e.to_string()))?;
        let text = self.send(Method::PUT, "/settings", Some(&settings))?;
        let saved: Value =
            serde_json::from_str(&text).map_err(|e| ClientError::BadResponse(e.to_string()))?;
        Ok(settings_of(&saved["settings"]))
    }
}

/// The `concierge` block of a settings object (the defaults for a file written before it).
fn settings_of(settings: &Value) -> ConciergeSettings {
    serde_json::from_value(settings["concierge"].clone()).unwrap_or_default()
}

// ---------------------------------------------------------------- mock (`--mock`)

/// Which concierge the mock shows (`--screen`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MockCase {
    /// On, with a digest of this morning.
    Digest,
    /// On, the digest is being written (the previous one stays visible).
    Running,
    /// On, nothing published yet.
    NoDigest,
    /// On, the daily budget is used up.
    Exhausted,
    /// On, the last wake-up failed.
    Failed,
    /// The agent file does not exist: HoneyPot chose what it runs on.
    Automatic,
    /// No agent file, and no harness that can run it.
    NoAgent,
    /// The agent file exists but its YAML is invalid.
    BadAgent,
}

impl MockCase {
    /// The case a `--screen` name asks for.
    pub fn of_screen(screen: &str) -> Option<Self> {
        Some(match screen {
            "home-digest" | "concierge-settings" => Self::Digest,
            "home-digest-running" => Self::Running,
            "home-digest-none" => Self::NoDigest,
            "home-digest-exhausted" => Self::Exhausted,
            "home-digest-failed" => Self::Failed,
            "concierge-settings-auto" => Self::Automatic,
            "concierge-settings-new" | "home-digest-off" => Self::NoAgent,
            "concierge-settings-error" => Self::BadAgent,
            _ => return None,
        })
    }
}

pub(super) const MOCK_AGENT_PATH: &str = r"C:\Users\camille\HoneyPot\agents\concierge.yaml";

/// The digest text of the mock: bold, a short list and three task links of the mock tasks.
pub(super) const MOCK_DIGEST: &str = "Depuis hier soir : **3 tâches finies**, dont [Documenter l'API v1](task:honeypot/t-docs) (la PR est prête). **2 décisions** t'attendent :\n\n- [Migrer l'API dates](task:api-events/t-dates) demande une permission depuis 6 h ;\n- [Vider le cache des projections](task:honeypot/t-cache) a échoué à l'étape de tests.\n\nCodex est en pause jusqu'à 14 h : [Connecteur Codex en ACP](task:honeypot/t-codex) attend le retour du quota.";

/// The digest the mock publishes when "Faire le point" is clicked.
pub(super) const MOCK_DIGEST_FRESH: &str = "À l'instant : rien de nouveau depuis le dernier point, sauf que [Import des tickets Azure DevOps](task:honeypot/t-azure) avance bien (étape 4 sur 7). **Aucune** décision ne devrait te bloquer d'ici ce soir.";

/// The state of the mock concierge.
pub struct MockState {
    pub view: ConciergeView,
    pub settings: ConciergeSettings,
}

impl MockState {
    pub fn new(case: MockCase, now: impl Fn(i64) -> Timestamp) -> Self {
        let digest = Digest {
            text: MOCK_DIGEST.to_owned(),
            published_at: now(2 * 3600 + 25 * 60),
            covers_since: Some(now(26 * 3600)),
            harness: Some("claude".into()),
            model: Some("haiku".into()),
        };
        let mut view = ConciergeView {
            enabled: true,
            agent_exists: true,
            agent_path: Some(MOCK_AGENT_PATH.into()),
            agent: Some(ConciergeAgent {
                harness: "claude".into(),
                model: Some("haiku".into()),
                effort: None,
                fallback: None,
            }),
            agent_error: None,
            status: ConciergeStatus::Idle,
            status_reason: None,
            wakeups_today: 3,
            max_wakeups_per_day: 20,
            task_wakeups_today: 12,
            max_task_wakeups_per_day: 200,
            spent_today: SpentToday {
                digest: WakeSpending {
                    sessions: 1,
                    input: 48_200,
                    output: 1_900,
                    cached: 31_000,
                    unknown: 0,
                },
                tasks: WakeSpending {
                    sessions: 12,
                    input: 96_400,
                    output: 5_300,
                    cached: 61_000,
                    unknown: 2,
                },
            },
            next_digest_at: Some(now(-(21 * 3600 + 35 * 60))),
            last_digest: Some(digest),
        };
        match case {
            MockCase::Digest => {}
            MockCase::Running => view.status = ConciergeStatus::Running,
            MockCase::NoDigest => view.last_digest = None,
            MockCase::Exhausted => {
                view.status = ConciergeStatus::BudgetExhausted;
                view.wakeups_today = 20;
            }
            MockCase::Failed => {
                view.status = ConciergeStatus::Failed;
                view.status_reason = Some("délai de 5 min dépassé".into());
            }
            MockCase::Automatic => view.agent_exists = false,
            MockCase::NoAgent => {
                view.enabled = false;
                view.agent_exists = false;
                view.agent = None;
                view.status = ConciergeStatus::Disabled;
                view.last_digest = None;
                view.next_digest_at = None;
                view.wakeups_today = 0;
            }
            MockCase::BadAgent => {
                view.status = ConciergeStatus::Disabled;
                view.agent_error = Some(
                    "agents/concierge.yaml, ligne 4 : harnais inconnu `claud` (attendu : claude, codex)"
                        .into(),
                );
            }
        }
        Self {
            view,
            settings: ConciergeSettings::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: &str = r#"{
        "enabled": true, "agent_exists": true, "agent_path": "C:\\hp\\agents\\concierge.yaml",
        "agent": {"harness": "claude", "model": "haiku", "effort": null, "fallback": null},
        "agent_error": null, "status": "idle", "status_reason": null,
        "wakeups_today": 3, "max_wakeups_per_day": 20,
        "task_wakeups_today": 7, "max_task_wakeups_per_day": 200,
        "spent_today": {"tasks": {"sessions": 7, "input": 900, "output": 40, "cached": 0, "unknown": 1}},
        "next_digest_at": "2026-12-04T08:00:00Z",
        "last_digest": {"text": "Bonjour **toi**", "published_at": "2026-12-03T08:00:00Z",
            "covers_since": "2026-12-02T08:00:00Z", "harness": "claude", "model": "haiku"}
    }"#;

    #[test]
    fn the_full_answer_reads() {
        let view = parse_view(FULL).unwrap();
        assert!(view.enabled && view.agent_exists);
        assert_eq!(view.status, ConciergeStatus::Idle);
        assert_eq!(view.agent.as_ref().unwrap().model.as_deref(), Some("haiku"));
        assert_eq!(view.wakeups_today, 3);
        assert_eq!(view.task_wakeups_today, 7);
        assert_eq!(view.max_task_wakeups_per_day, 200);
        assert_eq!(view.spent_today.tasks.input, 900);
        assert_eq!(view.spent_today.digest, WakeSpending::default());
        let digest = view.last_digest.unwrap();
        assert_eq!(digest.text, "Bonjour **toi**");
        assert!(digest.covers_since.is_some());
        assert!(view.next_digest_at.is_some());
    }

    #[test]
    fn a_sparse_answer_and_an_unknown_status_are_tolerated() {
        let view =
            parse_view(r#"{"enabled": false, "status": "napping", "future_field": 1}"#).unwrap();
        assert!(!view.enabled && !view.agent_exists);
        assert_eq!(view.status, ConciergeStatus::Unknown);
        assert!(view.last_digest.is_none() && view.agent.is_none());
        // A digest whose date is garbage is dropped, the rest stays.
        let view = parse_view(
            r#"{"enabled": true, "status": "failed", "status_reason": "boom",
                "last_digest": {"text": "x", "published_at": "yesterday"}}"#,
        )
        .unwrap();
        assert!(view.last_digest.is_none());
        assert_eq!(view.status, ConciergeStatus::Failed);
        assert_eq!(view.status_reason.as_deref(), Some("boom"));
        assert!(parse_view("not json").is_err());
    }

    #[test]
    fn every_status_has_a_translated_name() {
        for status in [
            ConciergeStatus::Idle,
            ConciergeStatus::Running,
            ConciergeStatus::Disabled,
            ConciergeStatus::BudgetExhausted,
            ConciergeStatus::QuotaPaused,
            ConciergeStatus::Failed,
            ConciergeStatus::Unknown,
        ] {
            let key = status.label_key();
            assert_ne!(honeypot_i18n::translate_in("fr", key, &[]), key);
            assert_ne!(honeypot_i18n::translate_in("en", key, &[]), key);
        }
        assert_eq!(
            ConciergeStatus::parse("budget_exhausted"),
            ConciergeStatus::BudgetExhausted
        );
    }

    #[test]
    fn digest_times_are_normalised_or_refused() {
        assert_eq!(normalize_digest_time("9:05").as_deref(), Some("09:05"));
        assert_eq!(normalize_digest_time(" 23:59 ").as_deref(), Some("23:59"));
        for bad in [
            "", "24:00", "09:60", "0900", "9:5", "ab:cd", "09:00:00", "-1:00",
        ] {
            assert_eq!(normalize_digest_time(bad), None, "{bad}");
        }
    }

    #[test]
    fn settings_ranges_follow_the_service() {
        let ok = ConciergeSettings::default();
        assert_eq!(ok.validate(), Ok(()));
        let with = |f: fn(&mut ConciergeSettings)| {
            let mut s = ok.clone();
            f(&mut s);
            s.validate()
        };
        assert!(with(|s| s.max_wakeups_per_day = 0).is_err());
        assert!(with(|s| s.max_wakeups_per_day = 501).is_err());
        assert!(with(|s| s.max_wakeups_per_day = 500).is_ok());
        assert!(with(|s| s.max_wake_minutes = 61).is_err());
        assert!(with(|s| s.max_wake_minutes = 0).is_err());
        assert!(with(|s| s.digest_time = "7h".into()).is_err());
    }

    #[test]
    fn the_settings_block_is_read_with_defaults() {
        let all: Value = serde_json::from_str(
            r#"{"settings":{"language":"fr","concierge":{"enabled":false,"digest_time":"07:30",
                "max_wakeups_per_day":10,"max_wake_minutes":3}}}"#,
        )
        .unwrap();
        let s = settings_of(&all["settings"]);
        assert!(!s.enabled);
        assert_eq!(s.digest_time, "07:30");
        assert_eq!((s.max_wakeups_per_day, s.max_wake_minutes), (10, 3));
        // A file written before the concierge: the defaults.
        let old: Value = serde_json::from_str(r#"{"settings":{"language":"fr"}}"#).unwrap();
        assert_eq!(settings_of(&old["settings"]), ConciergeSettings::default());
        // A block with a missing field keeps the other fields.
        let part: Value =
            serde_json::from_str(r#"{"settings":{"concierge":{"enabled":false}}}"#).unwrap();
        assert_eq!(settings_of(&part["settings"]).max_wakeups_per_day, 20);
    }

    #[test]
    fn the_agent_bodies_carry_only_what_changes() {
        assert_eq!(
            AgentPatch::harness("codex").to_json(),
            json!({"harness": "codex"})
        );
        assert_eq!(
            AgentPatch::model(" haiku ").to_json(),
            json!({"model": "haiku"})
        );
        assert_eq!(AgentPatch::model("  ").to_json(), json!({"model": null}));
        assert_eq!(
            AgentPatch::effort(Some("low")).to_json(),
            json!({"effort": "low"})
        );
        assert_eq!(
            AgentPatch::fallback(None).to_json(),
            json!({"fallback": null})
        );
        let draft = AgentDraft {
            harness: "claude".into(),
            model: Some(" ".into()),
            effort: Some("medium".into()),
        };
        assert_eq!(
            draft.to_json(),
            json!({"harness": "claude", "effort": "medium"})
        );
    }

    #[test]
    fn writes_read_saved_conflict_invalid_and_errors() {
        assert_eq!(write_outcome((201, "{}".into())), Ok(ConciergeWrite::Saved));
        let conflict = r#"{"error":{"code":"config_conflict","message":"x"}}"#;
        assert_eq!(
            write_outcome((409, conflict.into())),
            Ok(ConciergeWrite::Conflict)
        );
        let invalid = r#"{"error":{"code":"invalid_config","message":"x","diagnostics":[]}}"#;
        assert_eq!(
            write_outcome((422, invalid.into())),
            Ok(ConciergeWrite::Invalid(vec![]))
        );
        let exists = r#"{"error":{"code":"concierge_exists","message":"x"}}"#;
        let Err(ClientError::Api { code, .. }) = write_outcome((409, exists.into())) else {
            panic!("not an api error");
        };
        assert_eq!(code, "concierge_exists");
    }

    #[test]
    fn the_new_error_codes_are_translated() {
        for code in [
            "concierge_disabled",
            "concierge_busy",
            "concierge_budget_exhausted",
            "concierge_exists",
            "concierge_missing",
            "invalid_concierge_settings",
        ] {
            let text = ClientError::Api {
                code: code.into(),
                message: "x".into(),
            }
            .to_string();
            assert!(!text.contains(code), "{code} is not translated: {text}");
        }
    }

    #[test]
    fn every_demo_screen_has_a_case() {
        for screen in [
            "home-digest",
            "home-digest-running",
            "home-digest-none",
            "home-digest-exhausted",
            "home-digest-failed",
            "home-digest-off",
            "concierge-settings",
            "concierge-settings-auto",
            "concierge-settings-new",
            "concierge-settings-error",
        ] {
            assert!(MockCase::of_screen(screen).is_some(), "{screen}");
        }
        assert_eq!(MockCase::of_screen("home"), None);
    }
}
