//! The name of a task, from what the human wrote about it.

use honeypot_client::description::without_images;

const TITLE_CHARS: usize = 80;

/// The first line with words, without its Markdown marks, cut at a word.
pub fn title_of(text: &str) -> String {
    let text = without_images(text).replace("**", "");
    let line = text
        .lines()
        .map(|l| {
            let l = l.trim().trim_start_matches(['#', '-', '*', '>', ' ']);
            l.strip_prefix("[ ] ").unwrap_or(l).trim()
        })
        .find(|l| !l.is_empty())
        .unwrap_or_default();
    if line.chars().count() <= TITLE_CHARS {
        return line.to_owned();
    }
    let cut: String = line.chars().take(TITLE_CHARS).collect();
    let cut = match cut.rsplit_once(' ') {
        Some((words, _)) if words.chars().count() > TITLE_CHARS / 2 => words.to_owned(),
        _ => cut,
    };
    format!("{}…", cut.trim_end_matches([',', ';', ':', ' ', '.']))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_is_the_first_line_with_words() {
        assert_eq!(title_of("\n# **Fix** the images\nmore"), "Fix the images");
        assert_eq!(title_of("- [ ] Try it"), "Try it");
        assert_eq!(title_of("![a](attachments/a.png)\n"), "");
        assert_eq!(
            title_of("\n  # Trier les sessions\nsuite"),
            "Trier les sessions"
        );
        assert_eq!(title_of("- une puce"), "une puce");
        assert_eq!(title_of("- [ ] **trier** les dates"), "trier les dates");
        assert_eq!(
            title_of("![capture 1](attachments/capture-1.png)\nTrier"),
            "Trier"
        );
        assert_eq!(title_of("   \n"), "");
        let sentence = "Dans le programme, les sessions ne sont pas triées par heure de début quand \
                    on change de jour";
        assert_eq!(
            title_of(sentence),
            "Dans le programme, les sessions ne sont pas triées par heure de début quand on…"
        );
        assert!(title_of(&"é".repeat(200)).chars().count() <= TITLE_CHARS + 1);
        let long = title_of(&"word ".repeat(40));
        assert!(long.ends_with("word…") && long.chars().count() <= TITLE_CHARS + 1);
    }
}
