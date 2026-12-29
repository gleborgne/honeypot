//! Styles for a Markdown draft, in byte offsets from the start of the document.

use std::ops::Range;
use syntect::parsing::Scope;

use super::{Language, MOST_LINES, Names, Reader, Word};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Bold,
    Italic,
    Colour(Word),
}

/// Read the same grammar as a Markdown file, keeping emphasis too. Run off the UI thread.
pub fn markdown(text: &str) -> Vec<(Range<usize>, Mark)> {
    let Some(language) = Language::of("draft.md", "") else {
        return Vec::new();
    };
    let bold = Scope::new("markup.bold").unwrap();
    let italic = Scope::new("markup.italic").unwrap();
    let mut reader = Reader::new(language);
    let mut names = Names::default();
    let mut marks = Vec::new();
    let mut offset = 0;
    for line in text.split('\n').take(MOST_LINES) {
        reader.visit(line, |range, stack| {
            let Some(piece) = line.get(range.clone()) else {
                return;
            };
            let emphasis = stack.scopes.iter().rev().find_map(|&scope| {
                if bold.is_prefix_of(scope) {
                    Some(Mark::Bold)
                } else if italic.is_prefix_of(scope) {
                    Some(Mark::Italic)
                } else {
                    None
                }
            });
            if let Some(mark) = emphasis.or_else(|| names.word(stack, piece).map(Mark::Colour)) {
                marks.push((offset + range.start..offset + range.end, mark));
            }
        });
        offset += line.len() + 1;
    }
    marks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn styles_use_document_bytes_and_keep_markdown_and_fenced_code() {
        let text = "# Écran 🐝\r\n**fort** et *léger*\n```rust\nlet x = 42;\n```";
        let marks = markdown(text);
        let style = |word: &str| {
            let at = text.find(word).unwrap();
            marks.iter().find(|(r, _)| r.contains(&at)).map(|(_, m)| *m)
        };
        assert_eq!(style("Écran"), Some(Mark::Colour(Word::Keyword)));
        assert_eq!(style("fort"), Some(Mark::Bold));
        assert_eq!(style("léger"), Some(Mark::Italic));
        assert_eq!(style("42"), Some(Mark::Colour(Word::Value)));
        assert!(
            marks
                .iter()
                .all(|(range, _)| text.get(range.clone()).is_some())
        );
        assert!(
            marks
                .windows(2)
                .all(|pair| pair[0].0.end <= pair[1].0.start)
        );
    }
}
