//! What is left of the Codex subscription: `account/rateLimits/read`, asked without a
//! conversation, and `account/rateLimits/updated`, which comes while one runs.

use honeypot_core::{LimitReport, LimitWindow};
use jiff::Timestamp;
use serde_json::{Value, json};

use super::session::CodexSession;
use crate::HarnessError;

/// The limit of the whole account; Codex names the others after a model.
const MAIN: &str = "codex";

impl CodexSession {
    pub(super) async fn read_limits(&mut self) -> Result<LimitReport, HarnessError> {
        let answer = self.request("account/rateLimits/read", json!({})).await?;
        let mut windows = Vec::new();
        match answer["rateLimitsByLimitId"].as_object() {
            Some(limits) if !limits.is_empty() => {
                for snapshot in limits.values() {
                    windows.extend(snapshot_windows(snapshot));
                }
            }
            _ => windows = snapshot_windows(&answer["rateLimits"]),
        }
        if windows.is_empty() {
            return Err(HarnessError::Unsupported("give its limits".into()));
        }
        // The limits of the account before those of a model.
        windows.sort_by_key(|w| w.scope.is_some());
        Ok(LimitReport {
            windows,
            whole: true,
        })
    }
}

/// What a report says while a conversation runs. It may leave a window out.
pub(super) fn update(snapshot: &Value) -> Option<LimitReport> {
    let windows = snapshot_windows(snapshot);
    (!windows.is_empty()).then_some(LimitReport {
        windows,
        whole: false,
    })
}

fn snapshot_windows(snapshot: &Value) -> Vec<LimitWindow> {
    let limit = snapshot["limitId"].as_str().filter(|id| *id != MAIN);
    ["primary", "secondary"]
        .into_iter()
        .filter_map(|position| {
            let window = snapshot[position].as_object()?;
            Some(LimitWindow {
                id: match limit {
                    Some(limit) => format!("{limit}:{position}"),
                    None => position.to_owned(),
                },
                minutes: window
                    .get("windowDurationMins")
                    .and_then(Value::as_u64)
                    .and_then(|m| u32::try_from(m).ok()),
                scope: limit
                    .map(|limit| snapshot["limitName"].as_str().unwrap_or(limit).to_owned()),
                used: window
                    .get("usedPercent")
                    .and_then(Value::as_f64)
                    .and_then(LimitWindow::percent),
                resets_at: window
                    .get("resetsAt")
                    .and_then(Value::as_i64)
                    .filter(|s| *s > 0)
                    .and_then(|s| Timestamp::from_second(s).ok()),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snapshot_gives_its_windows() {
        let windows = snapshot_windows(&json!({
            "limitId": "codex",
            "primary": {"usedPercent": 11, "windowDurationMins": 300, "resetsAt": 1_900_000_000},
            "secondary": {"usedPercent": 40.5, "windowDurationMins": 10_080, "resetsAt": null}
        }));
        let read: Vec<_> = windows
            .iter()
            .map(|w| (w.id.as_str(), w.minutes, w.used, w.scope.as_deref()))
            .collect();
        assert_eq!(
            read,
            [
                ("primary", Some(300), Some(11), None),
                ("secondary", Some(10_080), Some(40), None)
            ]
        );
    }

    #[test]
    fn the_limit_of_a_model_keeps_its_name() {
        let windows = snapshot_windows(&json!({
            "limitId": "mini", "limitName": "Mini",
            "primary": {"usedPercent": 1}, "secondary": null
        }));
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].id, "mini:primary");
        assert_eq!(windows[0].scope.as_deref(), Some("Mini"));
        assert!(update(&json!({"primary": null})).is_none());
    }
}
