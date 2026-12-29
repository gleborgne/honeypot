//! The catalogs in memory: `locales/<lang>.yml`, flattened into dotted keys.
//!
//! A **debug** build reads the files of the source tree when it starts: changing a text compiles
//! nothing, restarting the program is enough. Every build embeds the catalogs so that a removed
//! worktree or an older checkout cannot leave the running program without its translations.

use std::collections::HashMap;
use std::sync::LazyLock;

use serde_yaml_ng::Value;

type Texts = HashMap<String, String>;

/// Every language with a catalog, sorted by code.
pub(crate) const LOCALES: [&str; 2] = ["en", "fr"];

static CATALOGS: LazyLock<[Texts; LOCALES.len()]> = LazyLock::new(|| LOCALES.map(load));

#[cfg(debug_assertions)]
fn load(locale: &str) -> Texts {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("locales");
    load_from(&folder, locale)
}

/// Local edits win, but the checkout may lack keys used by this binary.
#[cfg(debug_assertions)]
fn load_from(folder: &std::path::Path, locale: &str) -> Texts {
    let path = folder.join(format!("{locale}.yml"));
    let read = std::fs::read_to_string(&path)
        .map_err(|error| error.to_string())
        .and_then(|yaml| {
            let mut texts = parse(&yaml).map_err(|error| error.to_string())?;
            if yaml != embedded_source(locale) {
                for (key, value) in embedded(locale) {
                    texts.entry(key).or_insert(value);
                }
            }
            Ok(texts)
        });
    read.unwrap_or_else(|error| {
        eprintln!(
            "cannot use the texts of {}: {error}; using the ones of the build",
            path.display()
        );
        embedded(locale)
    })
}

#[cfg(not(debug_assertions))]
fn load(locale: &str) -> Texts {
    embedded(locale)
}

/// The texts inside the program. Should they be broken, the screens show the keys.
fn embedded(locale: &str) -> Texts {
    parse(embedded_source(locale)).unwrap_or_else(|error| {
        eprintln!("the embedded texts of {locale} are broken: {error}");
        Texts::new()
    })
}

fn embedded_source(locale: &str) -> &'static str {
    match locale {
        "fr" => include_str!("../locales/fr.yml"),
        _ => include_str!("../locales/en.yml"),
    }
}

fn parse(yaml: &str) -> Result<Texts, serde_yaml_ng::Error> {
    let root: Value = serde_yaml_ng::from_str(yaml)?;
    let mut texts = Texts::new();
    flatten("", &root, &mut texts);
    Ok(texts)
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

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::*;

    #[test]
    fn the_catalogs_of_the_source_tree_are_valid() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("locales");
        for locale in LOCALES {
            let yaml = std::fs::read_to_string(folder.join(format!("{locale}.yml"))).unwrap();
            assert!(!parse(&yaml).unwrap().is_empty(), "{locale}");
        }
    }

    #[test]
    fn a_source_tree_that_is_gone_leaves_the_texts_of_the_build() {
        let gone = std::path::Path::new("no-such-worktree/locales");
        for locale in LOCALES {
            assert!(!load_from(gone, locale).is_empty(), "{locale}");
        }
    }

    #[test]
    fn an_older_source_catalog_keeps_the_review_sentences_of_the_build() {
        let folder = std::env::temp_dir().join(format!("honeypot-old-i18n-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for locale in LOCALES {
            std::fs::write(
                folder.join(format!("{locale}.yml")),
                "ui.board.kind.review: Edited",
            )
            .unwrap();
            let texts = load_from(&folder, locale);
            assert_eq!(texts["ui.board.kind.review"], "Edited");
            for key in [
                "ui.glance.review.done_files.one",
                "ui.glance.review.done_files.other",
                "ui.glance.review.expects",
            ] {
                assert!(texts.contains_key(key), "{locale}: {key}");
            }
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_broken_catalog_leaves_the_texts_of_the_build() {
        let folder = std::env::temp_dir().join(format!("honeypot-i18n-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("en.yml"), "a: [unclosed").unwrap();
        let texts = load_from(&folder, "en");
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(!texts.is_empty());
    }
}
