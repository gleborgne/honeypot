//! `/theme.css`: the colors of the desktop app as CSS variables, `--hp-<name of the role>`. Light
//! or dark follows the phone, unless the page says `data-theme` on its root.

use std::fmt::Write;
use std::sync::OnceLock;

use honeypot_view::palette::{self, Color};
use honeypot_view::theme::Theme;

/// Roles that borrow the color of another one: `palette.rs` gives them no name.
const SHARED: [(&str, Color); 9] = [
    ("diff-add-fg", palette::DIFF_ADD_FG),
    ("diff-del-bg", palette::DIFF_DEL_BG),
    ("diff-del-fg", palette::DIFF_DEL_FG),
    ("code-keyword", palette::CODE_KEYWORD),
    ("code-string", palette::CODE_STRING),
    ("code-comment", palette::CODE_COMMENT),
    ("code-value", palette::CODE_VALUE),
    ("code-property", palette::CODE_PROPERTY),
    ("bubble", palette::BUBBLE),
];

pub(crate) fn css() -> &'static str {
    static CSS: OnceLock<String> = OnceLock::new();
    CSS.get_or_init(|| {
        let (light, dark) = (variables(&Theme::light()), variables(&Theme::dark()));
        format!(
            ":root{{color-scheme:light dark;{light}}}\n\
             @media (prefers-color-scheme:dark){{:root:not([data-theme=light]){{{dark}}}}}\n\
             :root[data-theme=light]{{color-scheme:light}}\n\
             :root[data-theme=dark]{{color-scheme:dark;{dark}}}\n"
        )
    })
}

fn variables(theme: &Theme) -> String {
    let named = Color::all().map(|color| (color.name(), color));
    let mut css = String::new();
    for (name, color) in named.chain(SHARED) {
        let _ = write!(css, "--hp-{name}:#{:06X};", theme.color(color));
    }
    css
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_themes_give_every_role() {
        let css = css();
        for role in ["bg", "surface-soft", "on-accent", "diff-del-fg"] {
            // Dark twice: asked by the phone, or chosen on the page.
            assert_eq!(css.matches(&format!("--hp-{role}:#")).count(), 3, "{role}");
        }
        assert!(css.contains("--hp-bg:#F6F5F1;") && css.contains("--hp-bg:#161513;"));
        assert!(!css.contains("_"));
        // Light holds against a phone in dark.
        assert!(css.contains("(prefers-color-scheme:dark){:root:not([data-theme=light]){"));
    }
}
