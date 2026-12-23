//! What an agent means by an error it only describes in words.

/// The account has no quota left, or is asked to slow down.
pub(crate) fn is_quota(text: &str) -> bool {
    has(
        text,
        &[
            "rate limit",
            "rate_limit",
            "quota",
            "usage limit",
            "too many requests",
            "429",
        ],
    )
}

/// Nobody is signed in. The words are common ones: ask only about an error of the account.
pub(crate) fn is_sign_in(text: &str) -> bool {
    has(text, &["auth", "log in", "login", "sign in", "api key"])
}

fn has(text: &str, words: &[&str]) -> bool {
    let text = text.to_lowercase();
    words.iter().any(|word| text.contains(word))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_say_what_an_error_is() {
        assert!(is_quota("429 Too Many Requests") && is_quota("Usage limit reached"));
        assert!(is_sign_in("No API key found for anthropic. Use /login."));
        assert!(!is_quota("Model not found") && !is_sign_in("Model not found"));
    }
}
