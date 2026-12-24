//! The catalogs in memory: `locales/<lang>.yml`, flattened into dotted keys.
//!
//! A **debug** build reads the files of the source tree when it starts: changing a text compiles
//! nothing, restarting the program is enough. A **release** build embeds them.

use std::collections::HashMap;
use std::sync::LazyLock;

use serde_yaml_ng::Value;

type Texts = HashMap<String, String>;

/// Every language with a catalog, sorted by code.
pub(crate) const LOCALES: [&str; 2] = ["en", "fr"];

static CATALOGS: LazyLock<[Texts; LOCALES.len()]> =
    LazyLock::new(|| LOCALES.map(|locale| parse(locale, &source(locale))));

#[cfg(debug_assertions)]
fn source(locale: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("locales")
        .join(format!("{locale}.yml"));
    std::fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!(
            "a debug build reads its texts from the source tree; cannot read {}: {error}",
            path.display()
        )
    })
}

#[cfg(not(debug_assertions))]
fn source(locale: &str) -> &'static str {
    match locale {
        "fr" => include_str!("../locales/fr.yml"),
        _ => include_str!("../locales/en.yml"),
    }
}

fn parse(locale: &str, yaml: &str) -> Texts {
    let root: Value =
        serde_yaml_ng::from_str(yaml).unwrap_or_else(|e| panic!("locales/{locale}.yml: {e}"));
    let mut texts = Texts::new();
    flatten("", &root, &mut texts);
    texts
}

fn flatten(path: &str, value: &Value, out: &mut Texts) {
    match value {
        Value::Mapping(map) => {
            for (key, value) in map {
                let Some(key) = key.as_str() else { continue };
                let path = if path.is_empty() {
                    key.to_owned()
                } else {
                    format!("{path}.{key}")
                };
                flatten(&path, value, out);
            }
        }
        Value::String(text) => {
            out.insert(path.to_owned(), text.clone());
        }
        Value::Number(n) => {
            out.insert(path.to_owned(), n.to_string());
        }
        Value::Bool(b) => {
            out.insert(path.to_owned(), b.to_string());
        }
        _ => {}
    }
}

/// The text of `key` in `locale`, else in English.
pub(crate) fn text(locale: &str, key: &str) -> Option<&'static str> {
    let of = |code: &str| {
        let at = LOCALES.iter().position(|l| *l == code)?;
        CATALOGS[at].get(key).map(String::as_str)
    };
    of(locale).or_else(|| of(crate::DEFAULT_LOCALE))
}

/// Every text of `locale` under `prefix.`, keyed by what follows it.
pub(crate) fn under(locale: &str, prefix: &str) -> std::collections::BTreeMap<String, String> {
    let Some(at) = LOCALES.iter().position(|l| *l == locale) else {
        return Default::default();
    };
    CATALOGS[at]
        .iter()
        .filter_map(|(key, text)| {
            let rest = key.strip_prefix(prefix)?.strip_prefix('.')?;
            Some((rest.to_owned(), text.clone()))
        })
        .collect()
}
