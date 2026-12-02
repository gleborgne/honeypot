//! Translation of the YAML reader's error texts (`config.diag.read_error`).
//!
//! `serde` and `serde_yaml_ng` only speak English ("missing field `name` at line 1 column 1").
//! The common shapes are recognised here and rendered from the catalogue
//! (`config.diag.serde.*`); anything else keeps the reader's text behind a translated prefix.

/// Renders the detail of a read error in `locale`.
pub fn read_error_text(locale: &str, detail: &str) -> String {
    let tr = |key: &str, args: &[(&str, String)]| honeypot_i18n::translate_in(locale, key, args);
    let detail = strip_location(detail.trim());
    // `serde_yaml_ng` prefixes the place in the document: "steps[1].agent: missing field …".
    let (path, message) = split_path(detail);
    let text = if let Some(field) = between_ticks(message, "missing field ") {
        tr("config.diag.serde.missing_field", &[("field", field)])
    } else if let Some(field) = between_ticks(message, "duplicate field ") {
        tr("config.diag.serde.duplicate_field", &[("field", field)])
    } else if let Some(field) = between_ticks(message, "unknown field ") {
        tr(
            "config.diag.serde.unknown_field",
            &[("field", field), ("expected", expected(message))],
        )
    } else if let Some(value) = between_ticks(message, "unknown variant ") {
        tr(
            "config.diag.serde.unknown_value",
            &[("value", value), ("expected", expected(message))],
        )
    } else if let Some(rest) = message.strip_prefix("invalid type: ") {
        let (found, wanted) = rest.split_once(", expected ").unwrap_or((rest, ""));
        tr(
            "config.diag.serde.invalid_type",
            &[("found", found.to_owned()), ("expected", wanted.to_owned())],
        )
    } else {
        tr(
            "config.diag.serde.unreadable",
            &[("detail", message.to_owned())],
        )
    };
    match path {
        Some(path) => format!("{path}{}{text}", sep(locale)),
        None => text,
    }
}

/// French puts a space before the colon, English does not.
fn sep(locale: &str) -> &'static str {
    if locale.starts_with("fr") {
        " : "
    } else {
        ": "
    }
}

/// Drops the trailing " at line 3 column 5": the line is shown apart.
fn strip_location(detail: &str) -> &str {
    match detail.rfind(" at line ") {
        Some(ix)
            if detail[ix + 9..]
                .split(" column ")
                .all(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())) =>
        {
            &detail[..ix]
        }
        _ => detail,
    }
}

/// "steps[1].agent: missing field `x`" → (Some("steps[1].agent"), "missing field `x`").
fn split_path(detail: &str) -> (Option<&str>, &str) {
    if let Some((path, rest)) = detail.split_once(": ")
        && !path.is_empty()
        && !path.contains(' ')
        && !path.contains('`')
    {
        return (Some(path), rest);
    }
    (None, detail)
}

/// The first `ticked` word after `prefix`, when `text` starts with it.
fn between_ticks(text: &str, prefix: &str) -> Option<String> {
    let rest = text.strip_prefix(prefix)?.strip_prefix('`')?;
    let end = rest.find('`')?;
    Some(rest[..end].to_owned())
}

/// "…, expected one of `a`, `b`" → "a, b"; "…, expected `a` or `b`" → "a, b".
fn expected(text: &str) -> String {
    let Some((_, list)) = text.split_once("expected ") else {
        return String::new();
    };
    let words: Vec<&str> = list.split('`').skip(1).step_by(2).collect();
    if words.is_empty() {
        list.to_owned()
    } else {
        words.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::read_error_text;

    #[test]
    fn common_shapes_are_translated() {
        assert_eq!(
            read_error_text("fr", "missing field `name` at line 1 column 1"),
            "champ « name » manquant"
        );
        assert_eq!(
            read_error_text("en", "missing field `name`"),
            "missing field \"name\""
        );
        assert_eq!(
            read_error_text(
                "fr",
                "steps[0]: unknown field `agnet`, expected one of `id`, `agent`"
            ),
            "steps[0] : champ inconnu « agnet » (attendu : id, agent)"
        );
        assert_eq!(
            read_error_text("en", "invalid type: string \"x\", expected u32"),
            "wrong type: string \"x\", expected u32"
        );
        assert!(read_error_text("fr", "did not find expected key").starts_with("YAML illisible"));
    }
}
