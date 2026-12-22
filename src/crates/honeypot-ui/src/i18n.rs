//! Thin helpers over `honeypot-i18n`. Every visible string goes through [`tr`] / [`trf`] with a
//! key `ui.<screen>.<element>` that exists in both catalogs (a test checks that).

use gpui_kit::SharedString;

/// Translates `key` in the current locale.
pub fn tr(key: &str) -> SharedString {
    honeypot_i18n::translate(key, &[]).into()
}

/// Translates `key` with `%{name}` arguments.
pub fn trf(key: &str, args: &[(&str, String)]) -> SharedString {
    honeypot_i18n::translate(key, args).into()
}

/// Lines worked out by `honeypot-view`, for a tooltip.
pub fn shared(lines: Vec<String>) -> Vec<SharedString> {
    lines.into_iter().map(Into::into).collect()
}

/// Same as [`trf`] for a single numeric argument named `n`.
pub fn trn(key: &str, n: impl ToString) -> SharedString {
    trf(key, &[("n", n.to_string())])
}

/// The two languages the UI offers, as `(code, label)`. The labels are language names, shown in
/// their own language, so they are not translated.
pub const LANGUAGES: [(&str, &str); 2] = [("fr", "Français"), ("en", "English")];

#[cfg(test)]
mod tests {

    /// Every `"ui.…"` string literal found in the sources of the app's four crates.
    fn ui_keys_in_sources() -> Vec<String> {
        fn walk(dir: &std::path::Path, out: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).expect("read src dir") {
                let path = entry.expect("dir entry").path();
                if path.is_dir() {
                    walk(&path, out);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let text = std::fs::read_to_string(&path).expect("read source");
                    let mut rest = text.as_str();
                    while let Some(at) = rest.find("\"ui.") {
                        rest = &rest[at + 1..];
                        if let Some(end) = rest.find('"') {
                            let key = &rest[..end];
                            let shaped = key.matches('.').count() >= 2 && !key.ends_with('.');
                            if shaped
                                && key.chars().all(|ch| {
                                    ch.is_ascii_lowercase()
                                        || ch.is_ascii_digit()
                                        || ch == '_'
                                        || ch == '.'
                                })
                            {
                                out.push(key.to_owned());
                            }
                            rest = &rest[end..];
                        }
                    }
                }
            }
        }
        let mut keys = Vec::new();
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        for name in [
            "honeypot-client",
            "honeypot-view",
            "honeypot-ui",
            "honeypot-desktop",
        ] {
            walk(&crates.join(name).join("src"), &mut keys);
        }
        keys.sort();
        keys.dedup();
        keys
    }

    #[test]
    fn every_ui_key_used_in_the_code_exists_in_both_catalogs() {
        let keys = ui_keys_in_sources();
        assert!(keys.len() > 50, "the scan found only {} keys", keys.len());
        let mut missing = Vec::new();
        for key in keys {
            for lang in ["en", "fr"] {
                let text = honeypot_i18n::translate_in(lang, &key, &[]);
                if text == key {
                    missing.push(format!("{lang}: {key}"));
                }
            }
        }
        assert!(
            missing.is_empty(),
            "keys missing in the catalogs:\n{}",
            missing.join("\n")
        );
    }
}
