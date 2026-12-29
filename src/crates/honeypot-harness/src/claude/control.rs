//! What HoneyPot tells a running Claude besides messages: stop this turn, use another model
//! or effort.
//!
//! These are `control_request` lines on stdin, answered by `control_response` lines on
//! stdout:
//!
//! ```text
//! {"type":"control_request","request_id":ID,"request":{"subtype":"interrupt","cancel_queued":true}}
//! {"type":"control_response","response":{"subtype":"success","request_id":ID,"response":{...}}}
//! ```
//!
//! The operations and their options (`interrupt` with `cancel_queued`, `set_model`, `stop_task`, the
//! `effortLevel` setting) are documented by the Agent SDK; the envelope is what the SDK
//! writes, which the docs do not describe. So nothing relies on an answer: a refused or
//! ignored setting is reported ([`HarnessEvent::SettingsRefused`]) and an interruption that
//! never ends is the caller's to give up on.
//!
//! An interrupted turn still ends with a `result` line. A message Claude had not read yet
//! may start a turn of its own around that moment, so the turn counts as stopped once the
//! request was answered **and** the last turn that started has ended.

use serde_json::{Value, json};

use crate::{HarnessError, LiveSettings};

/// Efforts the `effortLevel` setting takes. `max` is only a command-line value.
const LIVE_EFFORTS: &[&str] = &["low", "medium", "high", "xhigh"];

/// The requests in flight.
#[derive(Debug, Default)]
pub(super) struct Control {
    last_id: u64,
    interrupt: Option<Interrupt>,
    /// Setting changes Claude has not answered.
    settings: Vec<String>,
    /// The last question about the window of the context.
    window: Option<String>,
}

#[derive(Debug)]
struct Interrupt {
    id: String,
    answered: bool,
    /// No turn runs any more.
    ended: bool,
}

/// What a `control_response` line was about.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Answer {
    /// Nothing to do, or nothing this connector asked.
    Noted,
    /// Claude does not want to be interrupted this way.
    InterruptRefused,
    SettingsRefused(String),
    /// The size at which Claude sums up the conversation, in tokens.
    Window(u64),
}

impl Control {
    fn request(&mut self, request: &Value) -> (String, String) {
        self.last_id += 1;
        let id = format!("honeypot-{}", self.last_id);
        let line = json!({"type": "control_request", "request_id": id, "request": request});
        (id, format!("{line}\n"))
    }

    /// The line that stops the running turn. `ended`: only the end of the turn is awaited to
    /// be sure of it.
    pub(super) fn interrupt(&mut self, ended: bool) -> String {
        let (id, line) = self.request(&json!({"subtype": "interrupt", "cancel_queued": true}));
        self.interrupt = Some(Interrupt {
            id,
            answered: false,
            ended,
        });
        line
    }

    /// The line that stops a background command. Its end is told like any other end.
    pub(super) fn stop_task(&mut self, id: &str) -> String {
        self.request(&json!({"subtype": "stop_task", "task_id": id}))
            .1
    }

    /// The line that asks for the window of the context: the one of the model, or the lower one
    /// the person set (`autoCompactWindow`). The end of a turn only tells the one of the model.
    pub(super) fn ask_window(&mut self) -> String {
        let (id, line) = self.request(&json!({"subtype": "get_context_usage"}));
        self.window = Some(id);
        line
    }

    /// The lines that change `settings`.
    pub(super) fn configure(&mut self, settings: &LiveSettings) -> Result<String, HarnessError> {
        if let Some(effort) = &settings.effort
            && !LIVE_EFFORTS.contains(&effort.as_str())
        {
            return Err(HarnessError::Unsupported(format!(
                "effort `{effort}` in a running session"
            )));
        }
        let mut lines = String::new();
        if let Some(model) = &settings.model {
            let (id, line) = self.request(&json!({"subtype": "set_model", "model": model}));
            self.settings.push(id);
            lines.push_str(&line);
        }
        if let Some(effort) = &settings.effort {
            let (id, line) = self.request(&json!({
                "subtype": "apply_flag_settings",
                "settings": {"effortLevel": effort},
            }));
            self.settings.push(id);
            lines.push_str(&line);
        }
        Ok(lines)
    }

    pub(super) fn interrupting(&self) -> bool {
        self.interrupt.is_some()
    }

    /// A turn started (Claude read a message), or ended.
    pub(super) fn turn(&mut self, running: bool) {
        if let Some(interrupt) = &mut self.interrupt {
            interrupt.ended = !running;
        }
    }

    /// Whether the interruption is complete; it is forgotten then.
    pub(super) fn take_interrupted(&mut self) -> bool {
        self.interrupt.take_if(|i| i.answered && i.ended).is_some()
    }

    /// The setting changes nobody answered although a turn went by.
    pub(super) fn take_unanswered(&mut self) -> bool {
        !std::mem::take(&mut self.settings).is_empty()
    }

    /// Reads a `control_response` line.
    pub(super) fn answer(&mut self, line: &Value) -> Answer {
        let response = line.get("response").unwrap_or(&Value::Null);
        let text = |key: &str| response.get(key).and_then(Value::as_str);
        let Some(id) = text("request_id") else {
            return Answer::Noted;
        };
        let refused = text("subtype") == Some("error");
        if let Some(interrupt) = self.interrupt.as_mut().filter(|i| i.id == id) {
            interrupt.answered = true;
            return if refused {
                Answer::InterruptRefused
            } else {
                Answer::Noted
            };
        }
        if self.window.take_if(|asked| asked == id).is_some() {
            // An older Claude refuses: the end of the turn tells the window of the model.
            let window = response.pointer("/response/maxTokens");
            return match window.and_then(Value::as_u64).filter(|w| *w > 0) {
                Some(window) => Answer::Window(window),
                None => Answer::Noted,
            };
        }
        let before = self.settings.len();
        self.settings.retain(|s| s != id);
        if refused && self.settings.len() < before {
            return Answer::SettingsRefused(text("error").unwrap_or("refused").to_owned());
        }
        Answer::Noted
    }
}

/// `line` as an answer to a control request.
pub(super) fn control_response(line: &str) -> Option<Value> {
    // Cheap test first: every output line goes through here.
    if !line.contains("control_response") {
        return None;
    }
    let value: Value = serde_json::from_str(line.trim()).ok()?;
    (value.get("type").and_then(Value::as_str) == Some("control_response")).then_some(value)
}

/// Whether `line` ends a turn.
pub(super) fn is_result(line: &str) -> bool {
    line.contains("\"result\"")
        && serde_json::from_str::<Value>(line.trim())
            .is_ok_and(|v| v.get("type").and_then(Value::as_str) == Some("result"))
}

/// Whether the `result` line ends a turn Claude started itself, about a background command.
pub(super) fn is_own_turn(line: &str) -> bool {
    serde_json::from_str::<Value>(line.trim()).is_ok_and(|v| {
        v.pointer("/origin/kind").and_then(Value::as_str) == Some("task-notification")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(id: &str, subtype: &str) -> Value {
        json!({"type": "control_response",
            "response": {"subtype": subtype, "request_id": id, "error": "no"}})
    }

    #[test]
    fn an_interruption_needs_its_answer_and_the_end_of_the_turn() {
        let mut control = Control::default();
        control.interrupt(false);
        control.turn(false);
        assert!(!control.take_interrupted(), "not answered");
        // An unread message started a turn before the request was read.
        control.turn(true);
        assert_eq!(
            control.answer(&answer("honeypot-1", "success")),
            Answer::Noted
        );
        assert!(!control.take_interrupted(), "that turn runs");
        control.turn(false);
        assert!(control.take_interrupted());
        assert!(!control.interrupting());
    }

    #[test]
    fn settings_are_asked_one_by_one_and_can_be_refused() {
        let mut control = Control::default();
        let lines = control
            .configure(&LiveSettings {
                model: Some("opus".into()),
                effort: Some("high".into()),
            })
            .unwrap();
        assert_eq!(lines.lines().count(), 2);
        assert_eq!(
            control.answer(&answer("honeypot-1", "success")),
            Answer::Noted
        );
        assert_eq!(
            control.answer(&answer("honeypot-2", "error")),
            Answer::SettingsRefused("no".into())
        );
        assert!(!control.take_unanswered());
        assert_eq!(control.answer(&answer("other", "error")), Answer::Noted);
        let max = LiveSettings {
            model: None,
            effort: Some("max".into()),
        };
        assert!(control.configure(&max).is_err());
    }
}
