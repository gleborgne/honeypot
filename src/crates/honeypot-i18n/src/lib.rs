//! Shared translation catalogue for every HoneyPot crate (CLI now, desktop UI later).
//!
//! Every string a human can read (CLI output, validation diagnostics, API error messages meant
//! for people, UI labels) lives in `locales/<lang>.yml` **in this crate**, with an entry for
//! **each** supported language (`en` and `fr`). English is the fallback language.
//! Code, comments, logs and developer-facing errors stay in English and do not go through here.
//!
//! # Using a string
//!
//! ```
//! use honeypot_i18n::t;
//!
//! // Render in the current locale (see `set_locale`):
//! let _ = t!("config.severity.error");
//! // With named arguments (`%{name}` placeholders in the catalogue):
//! let _ = t!("cli.paths.data", path = "/tmp/honeypot");
//! // In an explicit locale, without touching the global one:
//! assert_eq!(honeypot_i18n::translate_in("fr", "config.severity.error", &[]), "erreur");
//! ```
//!
//! # Adding a string
//!
//! 1. Pick a key (see the naming convention below).
//! 2. Add it to **both** `locales/en.yml` and `locales/fr.yml` (nested YAML, one file per language;
//!    placeholders are written `%{name}`).
//! 3. Call `t!("your.key", name = value)`. The test `catalogues_have_the_same_keys` fails if a
//!    language is missing an entry.
//!
//! # Key naming convention
//!
//! Keys are lowercase, `snake_case` segments separated by dots:
//! `<area>.<feature>.<message>`.
//!
//! - `cli.<command>.<message>`: output of a CLI command, e.g. `cli.validate.summary`.
//! - `cli.error.<message>`: error context shown to the CLI user, e.g. `cli.error.write_file`.
//! - `config.diag.<message>`: validation diagnostics of `honeypot-config`, e.g.
//!   `config.diag.unknown_agent`. A diagnostic stores its key and arguments, and is rendered
//!   at display time so that any front end (CLI, desktop UI) shows it in the user's language.
//! - `config.severity.<level>`: severity labels.
//! - `ui.<screen>.<element>`: desktop UI labels (later), e.g. `ui.kanban.column.todo`.
//!
//! Argument names are `snake_case` and describe the value (`path`, `name`, `id`), not its type.
//!
//! # Choosing the locale
//!
//! [`init_from_env`] picks, in order: the `HONEYPOT_LANG` environment variable, the system
//! locale, then `en`. [`set_locale`] overrides it (e.g. the CLI `--lang` option or a UI setting).

rust_i18n::i18n!("locales", fallback = "en");

/// Environment variable that forces the language (`en`, `fr`, `fr-FR`...).
pub const LANG_ENV: &str = "HONEYPOT_LANG";

/// Fallback language.
pub const DEFAULT_LOCALE: &str = "en";

/// Languages that have a catalogue, sorted.
pub fn supported_locales() -> Vec<String> {
    let mut v: Vec<String> = _rust_i18n_available_locales()
        .into_iter()
        .map(|l| l.into_owned())
        .collect();
    v.sort();
    v
}

/// Maps a language tag (`fr`, `fr-FR`, `fr_FR.UTF-8`, `FR`) to a supported locale code.
/// Returns `None` when the language has no catalogue.
pub fn normalize_locale(tag: &str) -> Option<String> {
    let primary = tag
        .trim()
        .split(['-', '_', '.', '@'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    supported_locales().into_iter().find(|l| *l == primary)
}

/// Detects the language: `HONEYPOT_LANG`, then the system locale, then `en`.
pub fn detect_locale() -> String {
    let from_env = std::env::var(LANG_ENV)
        .ok()
        .and_then(|v| normalize_locale(&v));
    from_env
        .or_else(|| sys_locale::get_locale().and_then(|l| normalize_locale(&l)))
        .unwrap_or_else(|| DEFAULT_LOCALE.to_owned())
}

/// Sets the current locale from [`detect_locale`]. Call once at startup.
pub fn init_from_env() {
    rust_i18n::set_locale(&detect_locale());
}

/// Sets the current locale. An unsupported tag falls back to `en`.
/// Returns the locale code actually selected.
pub fn set_locale(tag: &str) -> String {
    let locale = normalize_locale(tag).unwrap_or_else(|| DEFAULT_LOCALE.to_owned());
    rust_i18n::set_locale(&locale);
    locale
}

/// The current locale code.
pub fn current_locale() -> String {
    rust_i18n::locale().to_string()
}

/// Translates `key` in the current locale, substituting `%{name}` placeholders.
pub fn translate(key: &str, args: &[(&str, String)]) -> String {
    translate_in(&current_locale(), key, args)
}

/// Translates `key` in an explicit locale (falls back to English, then to the key itself).
pub fn translate_in(locale: &str, key: &str, args: &[(&str, String)]) -> String {
    let mut text = match _rust_i18n_try_translate(locale, key) {
        Some(t) => t.into_owned(),
        None => return key.to_owned(),
    };
    for (name, value) in args {
        text = text.replace(&format!("%{{{name}}}"), value);
    }
    text
}

/// `t!("key")` or `t!("key", name = value, ...)`: translates in the current locale.
/// Argument values only need to implement `ToString`.
#[macro_export]
macro_rules! t {
    ($key:expr $(,)?) => {
        $crate::translate($key, &[])
    };
    ($key:expr, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::translate($key, &[$((stringify!($name), ($value).to_string())),+])
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn same_key_renders_in_both_languages() {
        let args = [("path", "/x".to_owned())];
        assert_eq!(translate_in("en", "cli.paths.data", &args), "data: /x");
        assert_eq!(translate_in("fr", "cli.paths.data", &args), "données : /x");
    }

    #[test]
    fn unknown_locale_falls_back_to_english_and_unknown_key_to_itself() {
        assert_eq!(translate_in("de", "config.severity.error", &[]), "error");
        assert_eq!(translate_in("en", "no.such.key", &[]), "no.such.key");
    }

    #[test]
    fn normalizes_language_tags() {
        assert_eq!(normalize_locale("fr_FR.UTF-8").as_deref(), Some("fr"));
        assert_eq!(normalize_locale("EN-us").as_deref(), Some("en"));
        assert_eq!(normalize_locale("de-DE"), None);
    }

    /// Every key of every language must exist in every other language.
    #[test]
    fn catalogues_have_the_same_keys() {
        fn keys(locale: &str) -> BTreeSet<String> {
            let text = std::fs::read_to_string(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("locales")
                    .join(format!("{locale}.yml")),
            )
            .unwrap_or_default();
            // Flatten the nested YAML by indentation (2 spaces per level).
            let mut path: Vec<String> = Vec::new();
            let mut out = BTreeSet::new();
            for line in text.lines().filter(|l| !l.trim().is_empty()) {
                let depth = (line.len() - line.trim_start().len()) / 2;
                let Some((name, value)) = line.trim().split_once(':') else {
                    continue;
                };
                path.truncate(depth);
                path.push(name.to_owned());
                if !value.trim().is_empty() {
                    out.insert(path.join("."));
                }
            }
            out
        }
        let locales = supported_locales();
        assert!(locales.len() >= 2, "{locales:?}");
        let reference = keys("en");
        assert!(!reference.is_empty());
        for locale in &locales {
            assert_eq!(keys(locale), reference, "locale {locale} differs from en");
        }
    }
}
