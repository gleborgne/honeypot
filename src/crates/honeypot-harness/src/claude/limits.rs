//! What is left of the Claude subscription.
//!
//! Two sources, both the official CLI: the control request `get_usage`, asked without any
//! prompt (the answer behind `/usage`; the SDK marks it as experimental), and the
//! `rate_limit_event` lines of a running conversation. HoneyPot never reads the sign-in of
//! Claude Code to ask the servers itself.

use honeypot_core::{LimitReport, LimitWindow};
use honeypot_process::SpawnSpec;
use jiff::Timestamp;
use serde_json::{Value, json};

use super::{ClaudeConfig, ClaudeHarness};
use crate::commands::{Question, within_time};
use crate::models::Talk;
use crate::{HarnessError, SessionSpec};

const FIVE_HOURS: u32 = 5 * 60;
const WEEK: u32 = 7 * 24 * 60;

/// The windows of the subscription, and the model each one limits.
const WINDOWS: [(&str, u32, Option<&str>); 4] = [
    ("five_hour", FIVE_HOURS, None),
    ("seven_day", WEEK, None),
    ("seven_day_opus", WEEK, Some("Opus")),
    ("seven_day_sonnet", WEEK, Some("Sonnet")),
];

pub(super) async fn read(
    config: &ClaudeConfig,
    spec: SessionSpec,
) -> Result<LimitReport, HarnessError> {
    let question = Question::new(spec);
    let mut spawn = SpawnSpec::new(&config.binary)
        .args(ClaudeHarness::build_args(config, &question.spec, None))
        // Nothing runs for a level: no MCP server, no hook, no saved session.
        .args([
            "--strict-mcp-config",
            "--no-session-persistence",
            "--settings",
            r#"{"disableAllHooks":true}"#,
        ])
        .cwd(&question.spec.workdir);
    for (name, value) in &question.spec.env {
        spawn = spawn.env(name, value);
    }
    let failed = |e: crate::models::ListError| HarnessError::Spawn(e.to_string());
    within_time(async {
        let mut talk = Talk::start(&spawn).map_err(failed)?;
        let mut answer = Value::Null;
        for request in [
            json!({"subtype": "initialize"}),
            json!({"subtype": "get_usage", "skip_behaviors": true}),
        ] {
            let id = request["subtype"].clone();
            talk.send(json!({"type": "control_request", "request_id": id, "request": request}))
                .await
                .map_err(failed)?;
            answer = talk
                .wait(|m| m["type"] == "control_response" && m["response"]["request_id"] == id)
                .await
                .map_err(failed)?;
            if answer["response"]["subtype"] == "error" {
                return Err(HarnessError::Unsupported("give its limits".into()));
            }
        }
        usage(&answer["response"]["response"])
            .ok_or_else(|| HarnessError::Unsupported("give its limits".into()))
    })
    .await
}

/// The answer to `get_usage`. `None`: no limit applies, or it is not known.
fn usage(answer: &Value) -> Option<LimitReport> {
    if answer["rate_limits_available"] == false {
        return None;
    }
    let limits = answer["rate_limits"].as_object()?;
    let window = |id: &str, minutes, scope: Option<&str>, value: &Value| {
        value.is_object().then(|| LimitWindow {
            id: id.to_owned(),
            minutes: Some(minutes),
            scope: scope.map(str::to_owned),
            used: value["utilization"].as_f64().and_then(LimitWindow::percent),
            resets_at: value["resets_at"].as_str().and_then(|at| at.parse().ok()),
        })
    };
    let mut windows: Vec<LimitWindow> = WINDOWS
        .iter()
        .filter_map(|(id, minutes, scope)| window(id, *minutes, *scope, limits.get(*id)?))
        .collect();
    let by_model = limits.get("model_scoped").and_then(Value::as_array);
    for value in by_model.into_iter().flatten() {
        let Some(model) = value["display_name"].as_str() else {
            continue;
        };
        let id = format!("seven_day_{}", model.to_lowercase());
        if windows.iter().all(|w| w.id != id) {
            windows.extend(window(&id, WEEK, Some(model), value));
        }
    }
    (!windows.is_empty()).then_some(LimitReport {
        windows,
        whole: true,
    })
}

/// The window of a `rate_limit_event`. `None`: it says nothing of a level.
pub(super) fn event(info: &Value) -> Option<LimitReport> {
    let kind = info["rateLimitType"].as_str()?;
    let (id, minutes, scope) = WINDOWS.iter().find(|(id, ..)| *id == kind)?;
    let used = if info["status"] == "rejected" {
        Some(100)
    } else {
        // A share here, a percentage in the answer to `get_usage`. The product may fall just
        // below the whole number the server gave.
        info["utilization"]
            .as_f64()
            .and_then(|share| LimitWindow::percent(share * 100.0 + 1e-6))
    };
    used.is_some().then(|| LimitReport {
        windows: vec![LimitWindow {
            id: (*id).to_owned(),
            minutes: Some(*minutes),
            scope: scope.map(str::to_owned),
            used,
            resets_at: info["resetsAt"]
                .as_i64()
                .and_then(|s| Timestamp::from_second(s).ok()),
        }],
        whole: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_gives_every_window() {
        let report = usage(&json!({
            "rate_limits_available": true,
            "rate_limits": {
                "five_hour": {"utilization": 73.4, "resets_at": "2030-01-01T10:00:00Z"},
                "seven_day": {"utilization": null, "resets_at": null},
                "seven_day_opus": null,
                "model_scoped": [
                    {"display_name": "Fable", "utilization": 12, "resets_at": null}],
                "extra_usage": {"is_enabled": false}
            }
        }))
        .unwrap();
        assert!(report.whole);
        let read: Vec<_> = report
            .windows
            .iter()
            .map(|w| (w.id.as_str(), w.scope.as_deref(), w.used))
            .collect();
        assert_eq!(
            read,
            [
                ("five_hour", None, Some(73)),
                ("seven_day", None, None),
                ("seven_day_fable", Some("Fable"), Some(12))
            ]
        );
        assert!(report.windows[0].resets_at.is_some());
    }

    #[test]
    fn an_account_without_limits_is_unknown() {
        assert_eq!(
            usage(&json!({"rate_limits_available": false, "rate_limits": null})),
            None
        );
        assert_eq!(usage(&json!({})), None);
    }

    #[test]
    fn an_event_gives_one_window() {
        let used = |info: Value| event(&info).map(|r| r.windows[0].used);
        assert_eq!(
            used(
                json!({"status": "allowed_warning", "rateLimitType": "five_hour",
                "utilization": 0.29, "resetsAt": 1_900_000_000})
            ),
            Some(Some(29))
        );
        assert_eq!(
            used(json!({"status": "rejected", "rateLimitType": "seven_day"})),
            Some(Some(100))
        );
        assert_eq!(
            used(json!({"status": "allowed", "rateLimitType": "five_hour"})),
            None
        );
        assert_eq!(
            used(json!({"status": "allowed", "rateLimitType": "overage", "utilization": 0.1})),
            None
        );
    }
}
