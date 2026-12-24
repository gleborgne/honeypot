//! Every error code the service can send has a translation (`api.error.<code>`) in every
//! catalogue: the clients show the translated text, never the English developer message.

use std::path::{Path, PathBuf};

/// The `.rs` files under `dir`, recursively.
fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read the sources") {
        let path = entry.expect("read the sources").path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// The string literals right after `ApiError::<constructor>(` (and after an optional
/// `StatusCode::X,` first argument).
fn codes_in(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(ix) = rest.find("ApiError::") {
        rest = &rest[ix + "ApiError::".len()..];
        let Some(open) = rest.find('(') else { break };
        let name = &rest[..open];
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_lowercase() || c == '_') {
            continue;
        }
        let mut args = rest[open + 1..].trim_start();
        if let Some(after) = args.strip_prefix("StatusCode::") {
            let Some(comma) = after.find(',') else {
                continue;
            };
            args = after[comma + 1..].trim_start();
        }
        if let Some(lit) = args.strip_prefix('"')
            && let Some(end) = lit.find('"')
        {
            out.push(lit[..end].to_owned());
        }
    }
    out
}

/// The codes an error of the store gives itself (`fn code`), sent as they are.
fn store_codes(file: &str) -> Vec<String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../honeypot-store/src");
    let text = std::fs::read_to_string(path.join(file)).expect("read the store");
    let start = text.find("pub fn code(&self)").expect("the codes");
    let body = &text[start..];
    let body = &body[..body.find("\n    }\n").unwrap_or(body.len())];
    body.split("=> \"")
        .skip(1)
        .filter_map(|s| s.split('"').next())
        .map(str::to_owned)
        .collect()
}

#[test]
fn every_error_code_is_translated() {
    let mut files = Vec::new();
    sources(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut files,
    );
    let mut codes: Vec<String> = files
        .iter()
        .flat_map(|f| codes_in(&std::fs::read_to_string(f).expect("read a source")))
        .chain(store_codes("settings.rs"))
        .chain(store_codes("accounts.rs"))
        .collect();
    codes.sort();
    codes.dedup();
    assert!(codes.len() > 10, "too few codes found: {codes:?}");
    let mut missing = Vec::new();
    for locale in honeypot_i18n::supported_locales() {
        for code in &codes {
            let key = format!("api.error.{code}");
            if honeypot_i18n::translate_in(&locale, &key, &[]) == key {
                missing.push(format!("{locale}: {key}"));
            }
        }
    }
    assert!(missing.is_empty(), "untranslated error codes: {missing:?}");
}
