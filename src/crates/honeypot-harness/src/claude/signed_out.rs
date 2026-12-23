//! Telling a signed-out Claude from any other failure.
//!
//! Only what the CLI reports as an error is looked at: a message of the agent that talks
//! about a 401 is ordinary text.

use serde_json::Value;

/// Error codes that always mean the sign-in is gone.
const SIGNED_OUT_CODES: &[&str] = &["token_revoked", "api_key_auth_disabled", "no_credential"];
/// Error codes that never do, whatever the text says.
const OTHER_CODES: &[&str] = &[
    "overloaded_error",
    "overloaded",
    "rate_limit_error",
    "rate_limit",
    "server_error",
    "api_error",
    "billing_error",
];

/// Environment variables with which Claude Code does not use the claude.ai sign-in, with the
/// name of the method they stand for. `ANTHROPIC_API_KEY` counts because headless runs
/// always use it.
const EXTERNAL_AUTH: &[(&str, &str)] = &[
    ("CLAUDE_CODE_USE_BEDROCK", "bedrock"),
    ("CLAUDE_CODE_USE_VERTEX", "vertex"),
    ("ANTHROPIC_BASE_URL", "gateway"),
    ("ANTHROPIC_AUTH_TOKEN", "gateway"),
    ("ANTHROPIC_API_KEY", "api_key"),
    ("CLAUDE_CODE_OAUTH_TOKEN", "oauth_token"),
];

/// How Claude is authenticated when it is not by the claude.ai sign-in, from the variables
/// `is_set` finds.
pub fn external_auth(is_set: impl Fn(&str) -> bool) -> Option<&'static str> {
    EXTERNAL_AUTH
        .iter()
        .find(|(name, _)| is_set(name))
        .map(|(_, method)| *method)
}

/// Whether `name` has a value in the environment of this process that is not a "no".
pub fn env_is_set(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| is_yes(&v))
}

/// An empty variable, `0` or `false` turns nothing on.
pub fn is_yes(value: &str) -> bool {
    !matches!(value.trim(), "" | "0" | "false")
}

/// Whether an `assistant` or `result` line that reports an error (`text`) says that Claude is
/// signed out. With `external` authentication there is no sign-in to miss: a refused key is an
/// ordinary error, which signing in would not solve.
pub(super) fn is_signed_out(line: &Value, text: &str, external: bool) -> bool {
    if external {
        return false;
    }
    let codes: Vec<&str> = [
        "/error",
        "/api_error",
        "/apiError",
        "/api_error/code",
        "/api_error/type",
        "/message/error/type",
    ]
    .iter()
    .filter_map(|p| line.pointer(p).and_then(Value::as_str))
    .collect();
    if codes.iter().any(|c| SIGNED_OUT_CODES.contains(c)) {
        return true;
    }
    let status = line
        .get("api_error_status")
        .and_then(Value::as_u64)
        .or_else(|| status_in(text));
    if status.is_some_and(|s| s != 401) {
        return false;
    }
    if codes.iter().any(|c| OTHER_CODES.contains(c)) {
        return false;
    }
    status == Some(401) || text.to_ascii_lowercase().contains("not logged in")
}

/// Whether what the CLI wrote on stderr before it ended says so.
pub(super) fn stderr_is_signed_out(text: &str, external: bool) -> bool {
    is_signed_out(&Value::Null, text, external)
}

/// The status of an `API Error: 401 …` text.
fn status_in(text: &str) -> Option<u64> {
    let (_, rest) = text.split_once("API Error: ")?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    (digits.len() == 3).then(|| digits.parse().ok()).flatten()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn signed_out() {
        for (line, text) in [
            (json!({"error": "token_revoked"}), ""),
            (json!({"api_error": "no_credential"}), "anything"),
            (json!({"error": "api_key_auth_disabled"}), ""),
            (json!({"api_error_status": 401}), "Unauthorized"),
            (
                json!({"error": "authentication_failed"}),
                "API Error: 401 {\"type\":\"error\"}",
            ),
            (json!({}), "Not logged in · Please run /login"),
        ] {
            assert!(is_signed_out(&line, text, false), "{line} {text}");
        }
    }

    #[test]
    fn not_signed_out() {
        for (line, text) in [
            (json!({"api_error_status": 429}), "not logged in"),
            (json!({"api_error_status": 529}), "Overloaded"),
            (json!({"api_error_status": 500}), "API Error: 401"),
            (json!({}), "API Error: 503 upstream"),
            (json!({}), "API Error: 4010"),
            (json!({"error": "overloaded_error"}), "not logged in"),
            (json!({"error": "rate_limit_error"}), "not logged in"),
            (json!({"error": "server_error"}), "not logged in"),
            (json!({"error": "unknown"}), "The tool printed 401"),
        ] {
            assert!(!is_signed_out(&line, text, false), "{line} {text}");
        }
    }

    #[test]
    fn a_refused_key_is_not_a_missing_sign_in() {
        assert!(!is_signed_out(&json!({"api_error_status": 401}), "", true));
        assert!(!is_signed_out(&json!({"error": "token_revoked"}), "", true));
        assert_eq!(external_auth(|n| n == "ANTHROPIC_API_KEY"), Some("api_key"));
        assert_eq!(external_auth(|_| false), None);
        assert!(!is_yes("0"));
    }
}
