//! A changed passage as the reader sees it: its words without the marks of Markdown, each one the
//! same, added or removed. A table or a block of code has no such line: it shows twice.

use super::blocks::{Block, BlockKind, OutlineTitle, blocks, outline};
use super::diff::{Compared, ComparedPart, WordChange, WordPiece};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drawn {
    /// A title, a point or a paragraph.
    pub kind: BlockKind,
    /// "2." for a point of a numbered list.
    pub number: Option<String>,
    pub runs: Vec<Run>,
}

/// A few words in a row that look the same.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub change: WordChange,
    pub bold: bool,
    pub code: bool,
    pub text: String,
}

/// The Markdown of a passage no line can say: before, then after.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shown {
    Words(Drawn),
    Blocks {
        removed: Option<String>,
        added: Option<String>,
    },
}

impl ComparedPart {
    /// `None` for what did not change.
    pub fn shown(&self) -> Option<Shown> {
        let piece = |change, text: &str| WordPiece {
            change,
            text: text.to_owned(),
        };
        let (words, before, after) = match self {
            Self::Same { .. } | Self::Heading(_) => return None,
            Self::Changed {
                words,
                before,
                after,
            } => (words.clone(), Some(before), Some(after)),
            Self::Added(text) => (vec![piece(WordChange::Added, text)], None, Some(text)),
            Self::Removed(text) => (vec![piece(WordChange::Removed, text)], Some(text), None),
        };
        if before.into_iter().chain(after).any(|text| is_block(text)) {
            return Some(Shown::Blocks {
                removed: before.cloned(),
                added: after.cloned(),
            });
        }
        let start = |text: Option<&String>| text.map(|text| prefix(text)).unwrap_or_default();
        let (old, new) = (start(before), start(after));
        let (kind, number) = if after.is_some() {
            (new.kind, new.number)
        } else {
            (old.kind, old.number)
        };
        Some(Shown::Words(Drawn {
            kind: kind.unwrap_or(BlockKind::Text),
            number,
            runs: runs(&words, [old.len, new.len]),
        }))
    }
}

/// The titles of a comparison, with the part each one is.
pub fn compared_outline(compared: &Compared) -> Vec<OutlineTitle> {
    let parts = compared.parts.iter().enumerate();
    parts
        .filter_map(|(part, change)| {
            let text = match change {
                ComparedPart::Heading(text) | ComparedPart::Added(text) => text,
                ComparedPart::Changed { after, .. } => after,
                _ => return None,
            };
            let cut: Vec<Block> = blocks(text, "");
            let title = outline(cut.get(..1)?).pop()?;
            Some(OutlineTitle {
                block: part,
                ..title
            })
        })
        .collect()
}

fn is_block(text: &str) -> bool {
    let text = text.trim_start();
    ["```", "~~~", "|", "!["]
        .iter()
        .any(|mark| text.starts_with(mark))
        || text.contains("\n|")
}

#[derive(Default)]
struct Prefix {
    kind: Option<BlockKind>,
    number: Option<String>,
    /// Bytes before the first word.
    len: usize,
}

fn prefix(text: &str) -> Prefix {
    let line = text.trim_start();
    let blank = text.len() - line.len();
    let marks = line.len() - line.trim_start_matches('#').len();
    if (1..=6).contains(&marks) && line[marks..].starts_with(' ') {
        return Prefix {
            kind: Some(BlockKind::Title(marks as u8)),
            number: None,
            len: blank + marks + 1,
        };
    }
    if ["- ", "* ", "+ "].iter().any(|mark| line.starts_with(mark)) {
        return Prefix {
            kind: Some(BlockKind::Point),
            number: None,
            len: blank + 2,
        };
    }
    let digits = line.len() - line.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let after = &line[digits..];
    if digits > 0 && (after.starts_with(". ") || after.starts_with(") ")) {
        return Prefix {
            kind: Some(BlockKind::Point),
            number: Some(line[..=digits].to_owned()),
            len: blank + digits + 2,
        };
    }
    Prefix {
        len: blank,
        ..Prefix::default()
    }
}

/// Before and after: which one a piece of text belongs to.
fn sides(change: WordChange) -> [bool; 2] {
    [change != WordChange::Added, change != WordChange::Removed]
}

fn runs(words: &[WordPiece], mut skip: [usize; 2]) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    // Of each side: a mark opened in a removed word says nothing about the ones that stay.
    let (mut bold, mut code) = ([false; 2], [false; 2]);
    for (at, piece) in words.iter().enumerate() {
        let on = sides(piece.change);
        let side = usize::from(on[1]);
        let cut = skip[side].min(piece.text.len());
        for side in [0, 1].into_iter().filter(|side| on[*side]) {
            skip[side] = skip[side].saturating_sub(piece.text.len());
        }
        let mut rest = piece.text.get(cut..).unwrap_or_default();
        let mut before = None;
        while let Some(letter) = rest.chars().next() {
            let toggle = |states: &mut [bool; 2]| {
                for side in [0, 1].into_iter().filter(|side| on[*side]) {
                    states[side] = !states[side];
                }
            };
            let next = rest[letter.len_utf8()..].chars().next();
            let taken = match letter {
                '`' => {
                    toggle(&mut code);
                    1
                }
                _ if code[side] => 0,
                '*' if next == Some('*') => {
                    toggle(&mut bold);
                    2
                }
                '*' if touches(before) || touches(next) => 1,
                '[' if has_address(rest, &words[at + 1..], on) => 1,
                ']' if next == Some('(') => rest.find(')').map_or(0, |end| end + 1),
                _ => 0,
            };
            if taken > 0 {
                rest = &rest[taken..];
                continue;
            }
            let shown = if letter == '\n' { ' ' } else { letter };
            push(&mut runs, piece.change, bold[side], code[side], shown);
            before = Some(letter);
            rest = &rest[letter.len_utf8()..];
        }
    }
    runs
}

fn touches(letter: Option<char>) -> bool {
    letter.is_some_and(|letter| !letter.is_whitespace())
}

/// The bracket opens a link: its address comes later on the same side.
fn has_address(rest: &str, later: &[WordPiece], on: [bool; 2]) -> bool {
    let same = later.iter().filter(|piece| {
        let theirs = sides(piece.change);
        (on[0] && theirs[0]) || (on[1] && theirs[1])
    });
    std::iter::once(rest)
        .chain(same.map(|piece| piece.text.as_str()))
        .any(|text| text.contains("]("))
}

fn push(runs: &mut Vec<Run>, change: WordChange, bold: bool, code: bool, letter: char) {
    if let Some(last) = runs.last_mut()
        && (last.change, last.bold, last.code) == (change, bold, code)
    {
        last.text.push(letter);
        return;
    }
    runs.push(Run {
        change,
        bold,
        code,
        text: letter.into(),
    });
}

#[cfg(test)]
mod tests {
    use super::super::diff::compare;
    use super::*;

    fn words(before: &str, after: &str) -> Vec<Drawn> {
        let compared = compare(before, after);
        let shown = compared.parts.iter().filter_map(ComparedPart::shown);
        shown
            .map(|shown| match shown {
                Shown::Words(drawn) => drawn,
                Shown::Blocks { .. } => panic!("a block"),
            })
            .collect()
    }

    /// `-gone- +came+` and the rest as it is.
    fn told(drawn: &Drawn) -> String {
        let runs = drawn.runs.iter();
        runs.map(|run| {
            let bold = if run.bold { "!" } else { "" };
            match run.change {
                WordChange::Same => format!("{bold}{}", run.text),
                WordChange::Added => format!("+{bold}{}+", run.text),
                WordChange::Removed => format!("-{bold}{}-", run.text),
            }
        })
        .collect()
    }

    #[test]
    fn the_marks_of_markdown_never_show() {
        let drawn = words(
            "- It takes **7,2 seconds** to show, in `loader.ts`",
            "- It takes **6,8 seconds** to show, in [the loader](src/loader.ts)",
        );
        let [drawn] = drawn.as_slice() else {
            panic!("{drawn:?}");
        };
        assert_eq!(drawn.kind, BlockKind::Point);
        assert_eq!(
            told(drawn),
            "It takes -!7,2-+!6,8+! seconds to show, in -loader.ts-+the loader+"
        );
    }

    #[test]
    fn a_point_keeps_its_number_and_a_title_its_level() {
        let drawn = words("2. Write the schema", "3. Write the schema");
        assert_eq!(drawn[0].number.as_deref(), Some("3."));
        assert_eq!(told(&drawn[0]), "Write the schema");
        let drawn = words("", "## Risks\n\n2 * 3 is *six*");
        assert_eq!(drawn[0].kind, BlockKind::Title(2));
        assert_eq!(told(&drawn[0]), "+Risks+");
        assert_eq!(told(&drawn[1]), "+2 * 3 is six+");
    }

    #[test]
    fn a_table_and_code_show_before_then_after() {
        let compared = compare("```\none two three\n```", "```\none two four\n```");
        let shown: Vec<_> = compared.parts.iter().filter_map(|p| p.shown()).collect();
        assert_eq!(
            shown,
            [Shown::Blocks {
                removed: Some("```\none two three\n```".into()),
                added: Some("```\none two four\n```".into()),
            }]
        );
    }

    #[test]
    fn the_title_of_the_document_is_not_compared() {
        use super::super::blocks::untitled;
        let text = "\n# The **plan**\n\nWords\n";
        assert_eq!(untitled(text, "The plan"), "\nWords\n");
        assert_eq!(untitled(text, "Another"), text);
        assert_eq!(untitled("The plan\n", "The plan"), "The plan\n");
    }

    #[test]
    fn the_outline_of_a_comparison_names_the_titles_in_view() {
        let compared = compare("## One\n\nOld words here\n", "## One\n\nNew words here\n");
        let titles = compared_outline(&compared);
        assert_eq!(titles.len(), 1);
        assert_eq!((titles[0].block, titles[0].text.as_str()), (0, "One"));
    }
}
