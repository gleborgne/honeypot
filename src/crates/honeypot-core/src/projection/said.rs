//! The last sentence of a message, as a card can quote it: one line of plain text.

use super::SAID_CHARS;

/// Ends that do not end a sentence.
const SHORT_FORMS: &[&str] = &["e.g", "i.e", "etc", "vs", "p. ex", "cf", "env", "approx"];

/// The last full sentence of `text`, without its Markdown. Code, tables, titles and quotations
/// are not sentences. `None` when nothing is left.
pub(super) fn last_sentence(text: &str) -> Option<String> {
    let mut fenced = false;
    let mut block: Vec<String> = Vec::new();
    let mut last: Vec<String> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with("```") || line.starts_with("~~~") {
            fenced = !fenced;
        }
        let words = (!fenced).then(|| prose(line)).flatten();
        // An empty line, a list entry or anything that is no prose ends the block.
        if (words.is_none() || starts_item(line)) && !block.is_empty() {
            last = std::mem::take(&mut block);
        }
        block.extend(words);
    }
    if !block.is_empty() {
        last = block;
    }
    let sentence = tail(&last.join(" "))?;
    Some(shortened(&sentence))
}

/// The words of a line, or `None` when it is not prose.
fn prose(line: &str) -> Option<String> {
    let skipped = ["```", "~~~", "|", "#", ">", "!["];
    if skipped.iter().any(|mark| line.starts_with(mark)) {
        return None;
    }
    let line = plain(item_text(line));
    line.chars().any(char::is_alphabetic).then_some(line)
}

fn starts_item(line: &str) -> bool {
    item_text(line).len() != line.len()
}

/// `- text`, `* text`, `3. text`, `[x] text` → `text`.
fn item_text(line: &str) -> &str {
    let bullet = ["- ", "* ", "+ ", "• "]
        .iter()
        .find_map(|mark| line.strip_prefix(mark));
    let numbered = || {
        let digits = line.bytes().take_while(u8::is_ascii_digit).count();
        let rest = &line[digits..];
        (digits > 0)
            .then(|| rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")))
            .flatten()
    };
    let text = bullet.or_else(numbered).unwrap_or(line).trim_start();
    ["[ ] ", "[x] ", "[X] "]
        .iter()
        .find_map(|mark| text.strip_prefix(mark))
        .unwrap_or(text)
}

/// Without `**`, `__`, backquotes, and with the words of a link instead of its address.
pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if let Some(after) = rest.strip_prefix("**").or_else(|| rest.strip_prefix("__")) {
            rest = after;
            continue;
        }
        if c == '['
            && let Some((words, after)) = link(rest)
        {
            out.push_str(words);
            rest = after;
            continue;
        }
        if c != '`' {
            out.push(c);
        }
        rest = &rest[c.len_utf8()..];
    }
    // `*word*`: a star against a word is a mark, one between spaces is a sign.
    let words = out.split_whitespace().map(|word| match word.len() {
        1 => word,
        _ => word.trim_start_matches('*').trim_end_matches('*'),
    });
    words.collect::<Vec<_>>().join(" ")
}

/// `[words](address)…` → the words, and what follows.
fn link(text: &str) -> Option<(&str, &str)> {
    let (words, after) = text.strip_prefix('[')?.split_once("](")?;
    let (_, after) = after.split_once(')')?;
    (!words.contains('[')).then_some((words, after))
}

/// The last sentence of a line. The end may lack its point: agents often stop there.
fn tail(text: &str) -> Option<String> {
    let text = text.trim();
    let mut start = 0;
    let mut starts = Vec::new();
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if !matches!(c, '.' | '!' | '?' | '…') {
            continue;
        }
        let end = at + c.len_utf8();
        let followed = chars.peek().is_some_and(|(_, next)| next.is_whitespace());
        // French puts a space before `!` and `?`: the mark still ends its sentence.
        if followed && !(c == '.' && is_short_form(&text[start..at])) {
            starts.push(end);
            start = end;
        }
    }
    let sentence = |from: usize| text[from..].trim().to_owned();
    let last = starts
        .last()
        .map_or_else(|| text.to_owned(), |at| sentence(*at));
    let last = match last.chars().any(char::is_alphabetic) {
        true => last,
        // Only a sign is left (`:-)`, a figure): the sentence before it.
        false => sentence(starts.iter().rev().nth(1).copied().unwrap_or(0)),
    };
    // What a colon announces is not there.
    let last = last.strip_suffix(':').map_or(last.as_str(), str::trim_end);
    (!last.is_empty()).then(|| last.to_owned())
}

fn is_short_form(before: &str) -> bool {
    let lower = before.to_lowercase();
    // `J. Doe`, `1. `: one letter or figure is not a sentence.
    let word = lower.rsplit(char::is_whitespace).next().unwrap_or_default();
    word.chars().count() <= 1
        || SHORT_FORMS.iter().any(|form| {
            let before = lower.strip_suffix(form);
            before.is_some_and(|b| b.chars().next_back().is_none_or(|c| !c.is_alphanumeric()))
        })
}

fn shortened(text: &str) -> String {
    if text.chars().count() <= SAID_CHARS {
        return text.to_owned();
    }
    let cut: String = text.chars().take(SAID_CHARS - 1).collect();
    // Between two words, unless the last one is endless.
    let whole = cut
        .rfind(' ')
        .filter(|at| *at > cut.len() / 2)
        .map_or(cut.as_str(), |at| &cut[..at]);
    format!("{}…", whole.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_sentence_comes_without_its_marks() {
        for (text, expected) in [
            ("One. Two is here.", "Two is here."),
            ("Done! Je lance les tests", "Je lance les tests"),
            (
                "Le menu est corrigé, je vérifie le clavier.",
                "Le menu est corrigé, je vérifie le clavier.",
            ),
            (
                "I changed `board.rs` and **the** [menu](a/b.rs).",
                "I changed board.rs and the menu.",
            ),
            (
                "First.\n\n## Result\n\nAll *good* now.\n\n```rust\nlet a = 1. ;\n```",
                "All good now.",
            ),
            (
                "Done:\n- the menu\n- the keys, in v1.2 of e.g. Linux",
                "the keys, in v1.2 of e.g. Linux",
            ),
            (
                "Two lines\nof one sentence. The end\nis here.",
                "The end is here.",
            ),
            ("It works.\n\n| a | b |\n|---|---|\n| 1 | 2 |", "It works."),
            ("Tu veux que je continue ?", "Tu veux que je continue ?"),
            ("Now the tests:", "Now the tests"),
            ("2 * 3 = 6 is right.", "2 * 3 = 6 is right."),
        ] {
            assert_eq!(last_sentence(text).as_deref(), Some(expected), "{text}");
        }
        assert_eq!(last_sentence("```\nx = 1\n```\n\n# Title\n\n—"), None);
    }

    #[test]
    fn a_long_sentence_is_cut_between_two_words() {
        let said = last_sentence(&"mots ".repeat(80)).unwrap();
        assert!(said.chars().count() <= SAID_CHARS);
        assert!(said.ends_with("mots…"), "{said}");
    }
}
