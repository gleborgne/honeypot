//! The session of an agent in words: how much it may do alone, its model, how full its context is,
//! and what happened to it on the way.

use honeypot_client::ConversationState;
use honeypot_core::{AccessMode, ContextUse, SessionSettings, SettingsChange};
use honeypot_i18n::{tr, trf};

/// The models offered for Claude Code. These names always stand for the latest of each.
pub const MODELS: [&str; 4] = ["opus", "sonnet", "haiku", "fable"];

/// The efforts of Claude Code, from the quickest to the deepest.
pub const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// What happened to the session, between two messages.
#[derive(Debug, Clone, PartialEq)]
pub enum Note {
    /// The human stopped the turn.
    Stopped,
    /// The harness summed the conversation up: tokens before and after.
    Compacted(Option<(u64, u64)>),
    SignedOut,
    /// What the human changed.
    Settings(SettingsChange),
}

impl Note {
    pub fn text(&self) -> String {
        match self {
            Self::Stopped => tr("ui.talk.note.stopped"),
            Self::Compacted(None) => tr("ui.talk.note.compacted"),
            Self::Compacted(Some((before, after))) => trf(
                "ui.talk.note.compacted_from",
                &[("before", thousands(*before)), ("after", thousands(*after))],
            ),
            Self::SignedOut => tr("ui.talk.note.signed_out"),
            Self::Settings(change) => {
                let mode = change
                    .mode
                    .map(|mode| trf("ui.talk.note.mode", &[("mode", mode_name(mode))]));
                let model = change
                    .model
                    .as_deref()
                    .map(|model| trf("ui.talk.note.model", &[("model", model_name(model))]));
                let effort = change.effort.as_deref().map(effort_line);
                let parts: Vec<String> = [mode, model, effort].into_iter().flatten().collect();
                parts.join(", ")
            }
        }
    }
}

/// What is new in `after`; `None`: nothing.
pub(super) fn settings_change(
    before: &SessionSettings,
    after: &SessionSettings,
) -> Option<SettingsChange> {
    let new = |before: &Option<String>, after: &Option<String>| {
        after.clone().filter(|value| before.as_ref() != Some(value))
    };
    let change = SettingsChange {
        mode: (before.mode != after.mode).then_some(after.mode),
        model: new(&before.model, &after.model),
        effort: new(&before.effort, &after.effort),
    };
    (change != SettingsChange::default()).then_some(change)
}

fn mode_key(mode: AccessMode) -> &'static str {
    match mode {
        AccessMode::AskAll => "ask_all",
        AccessMode::EditFreely => "edit_freely",
        AccessMode::FollowRules => "follow_rules",
        AccessMode::Full => "full",
    }
}

pub fn mode_name(mode: AccessMode) -> String {
    tr(&format!("ui.talk.mode.{}", mode_key(mode)))
}

/// What the agent does alone in this mode, and when it asks.
pub fn mode_hint(mode: AccessMode) -> String {
    tr(&format!("ui.talk.mode.{}.hint", mode_key(mode)))
}

/// "Claude Opus", "Claude Opus 4.1" for `claude-opus-4-1-20250805`; an unknown name as it is.
pub fn model_name(model: &str) -> String {
    let short = model.strip_prefix("claude-").unwrap_or(model);
    let (mut words, mut version) = (vec!["Claude".to_owned()], Vec::new());
    for part in short.split('-') {
        if part.is_empty() || !part.chars().all(|c| c.is_ascii_alphanumeric()) {
            return model.to_owned();
        }
        if part.chars().all(|c| c.is_ascii_digit()) {
            // A long number is the date of the model.
            if part.len() < 3 {
                version.push(part);
            }
        } else {
            words.push(super::harness_title(part));
        }
    }
    if !MODELS.iter().any(|known| short.contains(known)) {
        return model.to_owned();
    }
    if !version.is_empty() {
        words.push(version.join("."));
    }
    words.join(" ")
}

pub fn effort_name(effort: &str) -> String {
    if EFFORTS.contains(&effort) {
        tr(&format!("ui.talk.effort.{effort}"))
    } else {
        effort.to_owned()
    }
}

/// The same, alone on its line: "Medium".
pub fn effort_title(effort: &str) -> String {
    let name = effort_name(effort);
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => name,
    }
}

/// "effort medium".
pub fn effort_line(effort: &str) -> String {
    trf("ui.talk.effort.line", &[("effort", effort_name(effort))])
}

/// The models of the menu: the usual ones, and the one in use when it is another.
pub fn models(state: &ConversationState) -> Vec<String> {
    let mut models: Vec<String> = MODELS.map(str::to_owned).into();
    if let Some(model) = state.model.as_ref().filter(|m| !models.contains(m)) {
        models.insert(0, model.clone());
    }
    models
}

/// How full the memory of the agent is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextGauge {
    /// From 0 to 100.
    pub percent: u8,
    /// "84 000 of 200 000 tokens".
    pub detail: String,
}

/// `None`: the harness did not say.
pub fn context_gauge(context: &ContextUse) -> Option<ContextGauge> {
    let (tokens, window) = (context.tokens?, context.window.filter(|w| *w > 0)?);
    let percent = (tokens.saturating_mul(100) / window).min(100);
    Some(ContextGauge {
        percent: percent as u8,
        detail: trf(
            "ui.talk.context.detail",
            &[("tokens", thousands(tokens)), ("window", thousands(window))],
        ),
    })
}

/// "84 000", with spaces which never break a line.
fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (ix, digit) in digits.chars().enumerate() {
        if ix > 0 && (digits.len() - ix).is_multiple_of(3) {
            out.push('\u{a0}');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_has_a_name_to_read() {
        assert_eq!(model_name("opus"), "Claude Opus");
        assert_eq!(model_name("claude-opus-4-1-20250805"), "Claude Opus 4.1");
        assert_eq!(model_name("gemini-3-pro"), "gemini-3-pro");
        assert_eq!(model_name("us.anthropic/opus"), "us.anthropic/opus");
    }

    #[test]
    fn the_menu_keeps_the_model_in_use() {
        let with = |model: &str| ConversationState {
            model: Some(model.into()),
            ..ConversationState::default()
        };
        assert_eq!(models(&with("opus")), MODELS);
        assert_eq!(models(&with("claude-opus-4-1"))[0], "claude-opus-4-1");
    }

    #[test]
    fn the_gauge_needs_both_numbers() {
        let gauge = |tokens, window| context_gauge(&ContextUse { tokens, window });
        let half = gauge(Some(84_000), Some(200_000)).unwrap();
        assert_eq!(half.percent, 42);
        assert!(half.detail.contains("84\u{a0}000"));
        assert_eq!(gauge(Some(300), Some(200)).unwrap().percent, 100);
        assert_eq!(gauge(Some(1), None), None);
        assert_eq!(gauge(Some(1), Some(0)), None);
    }

    #[test]
    fn a_note_says_only_what_changed() {
        let before = SessionSettings {
            model: Some("opus".into()),
            ..SessionSettings::default()
        };
        let after = SessionSettings {
            effort: Some("high".into()),
            ..before.clone()
        };
        let change = settings_change(&before, &after).unwrap();
        assert_eq!((change.mode, change.model.as_deref()), (None, None));
        assert_eq!(Note::Settings(change).text(), effort_line("high"));
        assert_eq!(settings_change(&after, &after), None);
    }
}
