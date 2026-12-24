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
//! # Changing a string
//!
//! A debug build reads the catalogs of the source tree at startup: edit the text, restart the
//! program, nothing to compile. A release build embeds them.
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
//! - `ui.<screen>.<element>`: desktop UI labels (later), e.g. `ui.nav.agents`.
//!
//! Argument names are `snake_case` and describe the value (`path`, `name`, `id`), not its type.
//!
//! # Choosing the locale
//!
//! [`init_from_env`] picks, in order: the `HONEYPOT_LANG` environment variable, the system
//! locale, then `en`. [`set_locale`] overrides it (e.g. the CLI `--lang` option or a UI setting).

mod catalog;
mod thread_locale;

use std::sync::RwLock;

pub use thread_locale::{ThreadLocale, use_locale_here};

static LOCALE: RwLock<&'static str> = RwLock::new(DEFAULT_LOCALE);

/// Environment variable that forces the language (`en`, `fr`, `fr-FR`...).
pub const LANG_ENV: &str = "HONEYPOT_LANG";

/// Fallback language.
pub const DEFAULT_LOCALE: &str = "en";

/// Languages that have a catalogue, sorted.
pub fn supported_locales() -> Vec<String> {
    catalog::LOCALES.map(str::to_owned).to_vec()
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
    set_locale(&detect_locale());
}

/// Sets the current locale. An unsupported tag falls back to `en`.
/// Returns the locale code actually selected.
pub fn set_locale(tag: &str) -> String {
    let wanted = normalize_locale(tag);
    let locale = catalog::LOCALES
        .into_iter()
        .find(|l| Some(*l) == wanted.as_deref())
        .unwrap_or(DEFAULT_LOCALE);
    *LOCALE.write().unwrap_or_else(|p| p.into_inner()) = locale;
    locale.to_owned()
}

/// The current locale code: the one of this thread ([`use_locale_here`]), else the global one.
pub fn current_locale() -> String {
    if let Some(locale) = thread_locale::here() {
        return locale.to_owned();
    }
    LOCALE.read().unwrap_or_else(|p| p.into_inner()).to_string()
}

/// The texts whose key starts with `prefix` followed by a dot, without that prefix. A plural key
/// gives its two forms (`count.one`, `count.other`).
pub fn texts_under(locale: &str, prefix: &str) -> std::collections::BTreeMap<String, String> {
    let locale = normalize_locale(locale).unwrap_or_else(|| DEFAULT_LOCALE.to_owned());
    catalog::under(&locale, prefix)
}

/// Translates `key` in the current locale, substituting `%{name}` placeholders.
pub fn translate(key: &str, args: &[(&str, String)]) -> String {
    translate_in(&current_locale(), key, args)
}

/// Translates `key` in the current locale.
pub fn tr(key: &str) -> String {
    translate(key, &[])
}

/// Translates `key` with `%{name}` arguments.
pub fn trf(key: &str, args: &[(&str, String)]) -> String {
    translate(key, args)
}

/// Same as [`trf`] for a single numeric argument named `n`.
pub fn trn(key: &str, n: impl ToString) -> String {
    translate(key, &[("n", n.to_string())])
}

/// Plural category of `count` in `locale`: `"one"` or `"other"`.
///
/// French uses the singular for 0 and 1 ("0 fichier", "1 fichier"), English only for 1
/// ("0 files", "1 file").
pub fn plural_category(locale: &str, count: i64) -> &'static str {
    let singular = if locale.starts_with("fr") {
        (0..=1).contains(&count)
    } else {
        count == 1
    };
    if singular { "one" } else { "other" }
}

/// The number that picks the plural form: the argument `n`, else `count`, else the first
/// `%{name}` placeholder of `text` whose argument reads as an integer.
fn plural_count(text: &str, args: &[(&str, String)]) -> Option<i64> {
    let value = |name: &str| {
        args.iter()
            .find(|(k, _)| *k == name)
            .and_then(|(_, v)| v.trim().parse::<i64>().ok())
    };
    value("n").or_else(|| value("count")).or_else(|| {
        text.split("%{")
            .skip(1)
            .filter_map(|rest| rest.split_once('}').map(|(name, _)| name))
            .find_map(value)
    })
}

/// The raw catalogue text of `key`, with plural forms: a key written as a map
/// `{one: ..., other: ...}` resolves through [`plural_category`] of the count in `args`.
fn lookup(locale: &str, key: &str, args: &[(&str, String)]) -> Option<&'static str> {
    if let Some(text) = catalog::text(locale, key) {
        return Some(text);
    }
    let other = catalog::text(locale, &format!("{key}.other"))?;
    let count = plural_count(other, args).unwrap_or(0);
    let category = plural_category(locale, count);
    catalog::text(locale, &format!("{key}.{category}")).or(Some(other))
}

/// Translates `key` in an explicit locale (falls back to English, then to the key itself).
///
/// A key with plural forms (`key.one` / `key.other` in the catalogue) picks its form from the
/// count in `args` (`n`, `count`, or the first integer argument).
pub fn translate_in(locale: &str, key: &str, args: &[(&str, String)]) -> String {
    let mut text = match lookup(locale, key, args) {
        Some(t) => t.to_owned(),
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

    /// Flattens a catalogue file into its dotted keys, in file order (duplicates kept), by
    /// indentation (2 spaces per level). Quoted keys (`"ui.a.b":`) lose their quotes.
    fn flat_keys(locale: &str) -> Vec<String> {
        let text = catalogue_text(locale);
        let mut path: Vec<String> = Vec::new();
        let mut out = Vec::new();
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let depth = (line.len() - line.trim_start().len()) / 2;
            let (name, value) = if let Some(rest) = trimmed.strip_prefix('"') {
                let Some(end) = rest.find('"') else { continue };
                let Some(value) = rest[end + 1..].trim_start().strip_prefix(':') else {
                    continue;
                };
                (rest[..end].to_owned(), value)
            } else {
                let Some((name, value)) = trimmed.split_once(':') else {
                    continue;
                };
                (name.to_owned(), value)
            };
            path.truncate(depth);
            path.push(name);
            if !value.trim().is_empty() {
                out.push(path.join("."));
            }
        }
        out
    }

    fn catalogue_text(locale: &str) -> String {
        std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("locales")
                .join(format!("{locale}.yml")),
        )
        .unwrap_or_default()
    }

    /// Every key of every language must exist in every other language.
    #[test]
    fn catalogues_have_the_same_keys() {
        let keys = |locale: &str| flat_keys(locale).into_iter().collect::<BTreeSet<_>>();
        let locales = supported_locales();
        assert!(locales.len() >= 2, "{locales:?}");
        let reference = keys("en");
        assert!(!reference.is_empty());
        for locale in &locales {
            assert_eq!(keys(locale), reference, "locale {locale} differs from en");
        }
    }

    /// A key written twice (once nested, once flat `"a.b.c":`) silently keeps only one of its
    /// texts: refuse it.
    #[test]
    fn catalogues_have_no_duplicate_keys() {
        for locale in supported_locales() {
            let mut seen = BTreeSet::new();
            let dups: Vec<String> = flat_keys(&locale)
                .into_iter()
                .filter(|k| !seen.insert(k.clone()))
                .collect();
            assert!(dups.is_empty(), "locale {locale} defines twice: {dups:?}");
        }
    }

    /// Plural forms come in pairs, and a key is either plain or plural.
    #[test]
    fn plural_keys_have_one_and_other() {
        for locale in supported_locales() {
            let keys: BTreeSet<String> = flat_keys(&locale).into_iter().collect();
            for key in &keys {
                if let Some(base) = key.strip_suffix(".one") {
                    assert!(
                        keys.contains(&format!("{base}.other")),
                        "{locale}: {base} has `one` but no `other`"
                    );
                    assert!(!keys.contains(base), "{locale}: {base} is also a plain key");
                }
            }
        }
    }

    #[test]
    fn plural_forms_follow_the_language() {
        assert_eq!(plural_category("fr", 0), "one");
        assert_eq!(plural_category("fr", 1), "one");
        assert_eq!(plural_category("fr", 2), "other");
        assert_eq!(plural_category("en", 0), "other");
        assert_eq!(plural_category("en", 1), "one");
        let n = |n: i64| [("n", n.to_string())];
        assert_eq!(translate_in("en", "ui.agents.count", &n(1)), "1 agent");
        assert_eq!(translate_in("en", "ui.agents.count", &n(3)), "3 agents");
        assert_eq!(translate_in("fr", "ui.agents.count", &n(0)), "0 agent");
        assert_eq!(translate_in("fr", "ui.agents.count", &n(2)), "2 agents");
    }

    /// No "(s)" plural hacks and no "..." in the catalogues: plural forms and "…".
    #[test]
    fn catalogues_use_plural_forms_and_ellipsis() {
        for locale in supported_locales() {
            for (ix, line) in catalogue_text(&locale).lines().enumerate() {
                if line.trim_start().starts_with('#') {
                    continue;
                }
                assert!(!line.contains("(s)"), "{locale}.yml:{}: {line}", ix + 1);
                assert!(!line.contains("..."), "{locale}.yml:{}: {line}", ix + 1);
            }
        }
    }

    /// French speaks to the user with "tu", never "vous".
    #[test]
    fn french_uses_tu() {
        let words = [
            " vous ", " vous.", "vous,", "Vous ", " votre ", "Votre ", " vos ", "Vos ",
        ];
        for (ix, line) in catalogue_text("fr").lines().enumerate() {
            if line.trim_start().starts_with('#') {
                continue;
            }
            for w in words {
                assert!(!line.contains(w), "fr.yml:{} says {w:?}: {line}", ix + 1);
            }
        }
    }
}
