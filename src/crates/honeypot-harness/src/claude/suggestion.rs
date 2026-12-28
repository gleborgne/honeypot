//! What the human may answer, as Claude Code guesses it (`--prompt-suggestions`): one line after
//! the end of a turn, when there is a guess.

use serde_json::Value;

/// The text of a `prompt_suggestion` line. `None`: another line.
pub(super) fn suggestion(line: &str) -> Option<String> {
    // Most lines are long and are something else.
    if !line.contains("prompt_suggestion") {
        return None;
    }
    let v: Value = serde_json::from_str(line.trim()).ok()?;
    if v.get("type")?.as_str()? != "prompt_suggestion" {
        return None;
    }
    Some(v.get("suggestion")?.as_str()?.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::suggestion;

    #[test]
    fn only_its_own_line_is_a_suggestion() {
        let line = r#"{"type":"prompt_suggestion","suggestion":" run the tests ","uuid":"u"}"#;
        assert_eq!(suggestion(line).as_deref(), Some("run the tests"));
        let quoted = r#"{"type":"assistant","text":"prompt_suggestion"}"#;
        assert_eq!(suggestion(quoted), None);
        assert_eq!(suggestion("not json prompt_suggestion"), None);
    }
}
