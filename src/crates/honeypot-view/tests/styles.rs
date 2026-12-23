//! The look of the app is in the theme only (`honeypot_view::theme`): a screen that writes its own
//! color, text size, corner or shadow would not follow it.

use std::fs;
use std::path::{Path, PathBuf};

/// Where the values of the theme become GPUI types.
const THEME: &str = "honeypot-ui/src/theme.rs";

/// `(what a line must not hold, what to use)`. The spaces of the line are taken out first.
const FORBIDDEN: [(&str, &str); 19] = [
    ("text_size(px(", "theme::text_*()"),
    ("text_size(rems(", "theme::text_*()"),
    (".text_xs()", "theme::text_*()"),
    (".text_sm()", "theme::text_*()"),
    (".text_base()", "theme::text_*()"),
    (".text_lg()", "theme::text_*()"),
    (".text_xl()", "theme::text_*()"),
    ("corner_radii(px(", "theme::radius_*()"),
    (".rounded_sm()", "theme::radius_*()"),
    (".rounded_md()", "theme::radius_*()"),
    (".rounded_lg()", "theme::radius_*()"),
    (".rounded_xl()", "theme::radius_*()"),
    (".shadow_sm()", "theme::shadow_raised()"),
    (".shadow_md()", "theme::shadow_floating()"),
    (".shadow_lg()", "theme::shadow_floating()"),
    ("gpui_kit::white()", "c(theme::…)"),
    ("gpui_kit::black()", "c(theme::…)"),
    ("hsla(", "c(theme::…)"),
    ("font_family(\"", "theme::sans() or theme::mono()"),
];

fn sources(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).expect("a readable folder") {
        let path = entry.expect("a readable entry").path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|e| e == "rs") {
            found.push(path);
        }
    }
}

/// `0x` and exactly six digits: a color.
fn holds_a_color(line: &str) -> bool {
    line.match_indices("0x").any(|(at, _)| {
        let digits = line[at + 2..]
            .chars()
            .take_while(char::is_ascii_hexdigit)
            .count();
        digits == 6
    })
}

/// `.rounded(px(…))`, `.rounded_tl(px(…))`…
fn holds_a_radius(line: &str) -> bool {
    line.match_indices(".rounded").any(|(at, _)| {
        line[at..]
            .split_once('(')
            .is_some_and(|(_, value)| value.starts_with("px("))
    })
}

fn problem(line: &str) -> Option<&'static str> {
    if line.trim_start().starts_with("//") {
        return None;
    }
    let line: String = line.split_whitespace().collect();
    if holds_a_color(&line) {
        return Some("c(theme::…)");
    }
    if holds_a_radius(&line) {
        return Some("theme::radius_*()");
    }
    let found = FORBIDDEN.iter().find(|(text, _)| line.contains(text));
    found.map(|(_, instead)| *instead)
}

#[test]
fn the_screens_take_their_look_from_the_theme() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    for name in ["honeypot-desktop", "honeypot-ui"] {
        sources(&crates.join(name).join("src"), &mut files);
    }
    assert!(files.len() > 100, "the sources moved: {}", files.len());
    let mut problems = Vec::new();
    for file in files.iter().filter(|file| !file.ends_with(THEME)) {
        let text = fs::read_to_string(file).expect("a readable file");
        for (n, line) in text.lines().enumerate() {
            if let Some(instead) = problem(line) {
                problems.push(format!(
                    "{}:{}: use {instead}: {}",
                    file.display(),
                    n + 1,
                    line.trim()
                ));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn a_look_written_by_hand_is_seen() {
    for line in [
        ".text_size(px(15.))",
        "let amber = 0xE9A422;",
        ".rounded_tl(px(4.))",
        ".shadow_lg()",
    ] {
        assert!(problem(line).is_some(), "{line}");
    }
    for line in [
        ".rounded_full()",
        ".rounded(theme::radius())",
        "// 0xE9A422",
        "0x33 as f32",
    ] {
        assert!(problem(line).is_none(), "{line}");
    }
}
