//! What is left of the Antigravity subscription: `agy usage --output-format json`.
//!
//! That command came with agy 1.5.22 and never opens a browser. The older way,
//! `agy -p /usage`, may start a sign-in or be taken for a prompt: with an older agy the level
//! is unknown.

use honeypot_core::{LimitReport, LimitWindow};
use honeypot_process::{SpawnSpec, SupervisedChild};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt};

use crate::commands::within_time;
use crate::{HarnessError, SessionSpec};

const SINCE: [u32; 3] = [1, 5, 22];

pub(super) async fn read(
    program: &str,
    base_args: &[String],
    spec: &SessionSpec,
) -> Result<LimitReport, HarnessError> {
    let run = |args: &[&str]| {
        let mut spawn = SpawnSpec::new(program)
            .args(base_args)
            .args(args)
            .cwd(&spec.workdir)
            .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true");
        for (name, value) in &spec.env {
            spawn = spawn.env(name, value);
        }
        output(spawn)
    };
    let unsupported = || HarnessError::Unsupported("give its limits".into());
    within_time(async {
        if version(&run(&["--version"]).await?).is_none_or(|v| v < SINCE) {
            return Err(unsupported());
        }
        let answer = run(&["usage", "--output-format", "json"]).await?;
        answer
            .lines()
            .filter_map(|line| serde_json::from_str(line.trim()).ok())
            .find_map(|answer| usage(&answer))
            .or_else(|| usage(&serde_json::from_str(&answer).ok()?))
            .ok_or_else(unsupported)
    })
    .await
}

/// What a command prints. Dropped, it is stopped with all it started.
async fn output(spawn: SpawnSpec) -> Result<String, HarnessError> {
    let mut child =
        SupervisedChild::spawn(&spawn).map_err(|e| HarnessError::Spawn(e.to_string()))?;
    drop(child.stdin.take());
    if let Some(mut stderr) = child.stderr.take() {
        tokio::spawn(async move {
            let _ = tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await;
        });
    }
    let mut stdout = child.stdout.take().ok_or(HarnessError::Closed)?;
    // Outside the reading: what was read stays when the end of the program cuts it.
    let mut text = Vec::new();
    // A server it started may keep the pipe open after it ended.
    let ended = tokio::select! {
        read = read_all(&mut stdout, &mut text) => { read?; false }
        _ = child.wait() => true,
    };
    if ended {
        let rest = read_all(&mut stdout, &mut text);
        let _ = tokio::time::timeout(std::time::Duration::from_millis(500), rest).await;
    }
    Ok(String::from_utf8_lossy(&text).into_owned())
}

/// Dropped before its end, it loses nothing (`read_to_string` forgets what it had).
async fn read_all(from: &mut (impl AsyncRead + Unpin), text: &mut Vec<u8>) -> std::io::Result<()> {
    while from.read_buf(text).await? > 0 {}
    Ok(())
}

fn version(text: &str) -> Option<[u32; 3]> {
    text.split_whitespace().find_map(|word| {
        let mut parts = word.trim_start_matches('v').split('.').map(|part| {
            let digits = part.find(|c: char| !c.is_ascii_digit());
            part[..digits.unwrap_or(part.len())].parse().ok()
        });
        Some([parts.next()??, parts.next()??, parts.next()??])
    })
}

/// The answer of `agy usage`. `None`: it is not one, or no group has a limit.
fn usage(answer: &Value) -> Option<LimitReport> {
    if answer["status"] != "SUCCESS" || answer["command"]["name"] != "usage" {
        return None;
    }
    let mut windows = Vec::new();
    for group in answer["command"]["data"]["groups"].as_array()? {
        let scope = group["name"].as_str().map(str::to_owned);
        for bucket in group["buckets"].as_array().into_iter().flatten() {
            // Disabled: nothing is counted there.
            let Some(id) = bucket["id"].as_str().filter(|_| bucket["disabled"] != true) else {
                continue;
            };
            windows.push(LimitWindow {
                id: id.to_owned(),
                minutes: match bucket["window"].as_str() {
                    Some("5h") => Some(5 * 60),
                    Some("weekly") => Some(7 * 24 * 60),
                    _ => None,
                },
                scope: scope.clone(),
                used: bucket["remaining_fraction"]
                    .as_f64()
                    .and_then(|left| LimitWindow::percent((1.0 - left) * 100.0 + 1e-6)),
                // agy writes the year 1970 when no reset is planned.
                resets_at: bucket["reset_time"]
                    .as_str()
                    .and_then(|at| at.parse::<jiff::Timestamp>().ok())
                    .filter(|at| at.as_second() > 0),
            });
        }
    }
    (!windows.is_empty()).then_some(LimitReport {
        windows,
        whole: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn each_bucket_is_a_window_of_its_group() {
        let report = usage(
            &json!({"status": "SUCCESS", "command": {"name": "usage", "data":
            {"groups": [{"name": "Gemini", "buckets": [
                {"id": "gemini-5h", "window": "5h", "remaining_fraction": 0.54,
                    "reset_time": "2030-01-01T00:00:00Z"},
                {"id": "gemini-weekly", "window": "weekly", "remaining_fraction": 1,
                    "reset_time": "1970-01-01T00:00:00Z"},
                {"id": "off", "remaining_fraction": 1, "disabled": true}]}]}}}),
        )
        .unwrap();
        let read: Vec<_> = report
            .windows
            .iter()
            .map(|w| (w.id.as_str(), w.minutes, w.used, w.resets_at.is_some()))
            .collect();
        assert_eq!(
            read,
            [
                ("gemini-5h", Some(300), Some(46), true),
                ("gemini-weekly", Some(10_080), Some(0), false)
            ]
        );
        assert!(usage(&json!({"status": "ERROR", "error": "x"})).is_none());
    }

    #[test]
    fn the_version_is_read() {
        assert_eq!(version("1.6.4\n"), Some([1, 6, 4]));
        assert_eq!(version("agy v1.5.21-beta"), Some([1, 5, 21]));
        assert_eq!(version("agy"), None);
        assert!([1, 5, 21] < SINCE && [1, 10, 0] > SINCE);
    }
}
