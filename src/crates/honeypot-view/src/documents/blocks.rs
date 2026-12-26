//! The text of a document cut into its passages: a title, a paragraph, a point of a list, a table, a
//! block of code. The screen draws them one by one: it knows where each one is, so it can show the
//! outline, go to a title, and let the keyboard walk from one passage to the next.

use std::collections::HashMap;
use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    /// Its level, from 1.
    Title(u8),
    Text,
    /// A point of a list, with what is nested under it.
    Point,
    Code,
    Table,
    /// A line across the page: nothing to select.
    Line,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub kind: BlockKind,
    /// Markdown that reads alone.
    pub text: String,
    /// What the keyboard selects, one after the other, in `text`: the whole block, or each row of
    /// a table.
    pub stops: Vec<Range<usize>>,
}

/// A title of the text, for the outline at its side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineTitle {
    /// The block it is.
    pub block: usize,
    pub text: String,
}

/// `title`: the one of the document. A text that starts with it does not say it twice.
pub fn blocks(text: &str, title: &str) -> Vec<Block> {
    let mut cut = Cut::default();
    for line in text.lines() {
        cut.line(line);
    }
    cut.end();
    let mut blocks: Vec<Block> = cut.blocks.into_iter().map(Open::close).collect();
    let is_title = |block: &Block| {
        block.kind == BlockKind::Title(1) && plain(&block.text).eq_ignore_ascii_case(title.trim())
    };
    if blocks.first().is_some_and(is_title) {
        blocks.remove(0);
    }
    give_addresses(&mut blocks, &cut.addresses, text.len());
    blocks
}

/// The addresses copied into the blocks weigh at most this, or twice the document.
const COPIED: usize = 64 * 1024;

/// A link written `[here][1]` finds its address in the block that has it, and no other one. Past
/// the limit, a link reads as it was written.
fn give_addresses(blocks: &mut [Block], addresses: &[String], length: usize) {
    let mut known: HashMap<String, &str> = HashMap::new();
    for line in addresses {
        if let Some((name, _)) = line[1..].split_once("]: ") {
            // Written twice: the first one counts.
            known.entry(link_name(name)).or_insert(line);
        }
    }
    let mut left = COPIED.max(2 * length);
    for block in blocks.iter_mut().filter(|_| !known.is_empty()) {
        let mut needed: Vec<&str> = Vec::new();
        for name in bracketed(&block.text) {
            let address = known.get(&link_name(name)).copied();
            let new = address.filter(|line| line.len() <= left && !needed.contains(line));
            if let Some(line) = new {
                left -= line.len();
                needed.push(line);
            }
        }
        if !needed.is_empty() {
            block.text = format!("{}\n\n{}\n", block.text, needed.join("\n"));
        }
    }
}

/// What stands between brackets, the innermost ones.
fn bracketed(text: &str) -> impl Iterator<Item = &str> {
    let mut opened = None;
    text.char_indices().filter_map(move |(at, letter)| {
        match letter {
            '[' => opened = Some(at + 1),
            ']' => return opened.take().map(|from| &text[from..at]),
            _ => {}
        }
        None
    })
}

/// "Page  1" and "page 1" name the same link.
fn link_name(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    words.join(" ").to_lowercase()
}

/// The text without the title of the document at its start: the page says it above.
pub fn untitled<'a>(text: &'a str, title: &str) -> &'a str {
    let start = text.trim_start();
    let (first, rest) = start.split_once('\n').unwrap_or((start, ""));
    let same = first.starts_with("# ") && plain(first).eq_ignore_ascii_case(title.trim());
    if same { rest } else { text }
}

/// The titles worth a line at the side: those of the first two levels, or of the highest one there
/// is.
pub fn outline(blocks: &[Block]) -> Vec<OutlineTitle> {
    let level = |block: &Block| match block.kind {
        BlockKind::Title(level) => Some(level),
        _ => None,
    };
    let Some(highest) = blocks.iter().filter_map(level).min() else {
        return Vec::new();
    };
    let shown = |block: &Block| level(block).is_some_and(|level| level <= highest.max(2));
    let titles = blocks.iter().enumerate().filter(|(_, block)| shown(block));
    titles
        .map(|(at, block)| OutlineTitle {
            block: at,
            text: plain(&block.text),
        })
        .filter(|title| !title.text.is_empty())
        .collect()
}

/// A title without its marks: "Où `loader.ts` attend" for "## Où `loader.ts` attend".
fn plain(title: &str) -> String {
    let first = title.lines().next().unwrap_or_default();
    let text = first.trim().trim_matches('#').trim();
    let mut out = String::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        // The words of a link, without its address.
        if c == '['
            && let Some((words, after)) = rest[1..].split_once("](")
            && let Some((_, after)) = after.split_once(')')
        {
            out.push_str(words);
            rest = after;
            continue;
        }
        if !matches!(c, '*' | '`') {
            out.push(c);
        }
        rest = &rest[c.len_utf8()..];
    }
    out
}

#[derive(Default)]
struct Cut {
    blocks: Vec<Open>,
    /// The last block takes the next lines.
    open: bool,
    /// Blank lines not given to any block yet.
    blank: usize,
    /// What closes the block of code being read.
    fence: Option<String>,
    addresses: Vec<String>,
}

struct Open {
    kind: BlockKind,
    lines: Vec<String>,
}

impl Open {
    fn close(self) -> Block {
        let mut kind = self.kind;
        if kind == BlockKind::Text {
            match self.lines.get(1).map(|line| line.trim()) {
                Some(line) if is_all(line, '=') => kind = BlockKind::Title(1),
                Some(line) if self.lines[0].contains('|') && is_table_rule(line) => {
                    kind = BlockKind::Table;
                }
                Some(line) if self.lines.len() == 2 && is_all(line, '-') => {
                    kind = BlockKind::Title(2);
                }
                _ => {}
            }
        }
        let text = self.lines.join("\n");
        let stops = match kind {
            BlockKind::Line => Vec::new(),
            BlockKind::Table => rows(&text),
            _ => std::iter::once(0..text.len()).collect(),
        };
        Block { kind, text, stops }
    }
}

/// The rows of a table, without the line that rules it.
fn rows(text: &str) -> Vec<Range<usize>> {
    let mut at = 0;
    let mut rows = Vec::new();
    for (ix, line) in text.split('\n').enumerate() {
        if ix != 1 {
            rows.push(at..at + line.len());
        }
        at += line.len() + 1;
    }
    rows
}

impl Cut {
    fn line(&mut self, line: &str) {
        if let Some(fence) = &self.fence {
            let closes =
                line.trim().starts_with(fence.as_str()) && is_all(line.trim(), fence_of(fence));
            self.give(line);
            if closes {
                self.fence = None;
                // A block of code inside a point of a list goes on with the point.
                self.open = self.kind() != Some(BlockKind::Code);
            }
            return;
        }
        if line.trim().is_empty() {
            self.blank += 1;
            // Only a point of a list goes on after a blank line.
            self.open = self.open && self.kind() == Some(BlockKind::Point);
            return;
        }
        let indent = line.len() - line.trim_start().len();
        let words = line.trim_start();
        let in_point = self.open && self.kind() == Some(BlockKind::Point);
        if in_point && indent >= 2 {
            self.fence = fence_start(words);
            self.give(line);
            return;
        }
        if let Some(fence) = fence_start(words) {
            self.fence = Some(fence);
            self.start(BlockKind::Code, line);
        } else if let Some(level) = title_level(words) {
            self.start(BlockKind::Title(level), line);
            self.open = false;
        } else if self.is_address(words) {
            self.addresses.push(words.to_owned());
        } else if is_line(words) && !(self.open && self.kind() == Some(BlockKind::Text)) {
            self.start(BlockKind::Line, line);
            self.open = false;
        } else if indent < 4 && self.starts_point(words) {
            self.start(BlockKind::Point, line);
        } else if indent >= 4 && !self.open {
            // Code by its margin: each blank line inside makes a block of its own.
            self.start(BlockKind::Code, line);
        } else if self.open && self.blank == 0 {
            self.give(line);
        } else {
            self.start(BlockKind::Text, line);
        }
    }

    fn end(&mut self) {
        self.open = false;
    }

    fn kind(&self) -> Option<BlockKind> {
        self.blocks.last().map(|block| block.kind)
    }

    fn start(&mut self, kind: BlockKind, line: &str) {
        self.blank = 0;
        self.open = true;
        self.blocks.push(Open {
            kind,
            lines: vec![line.to_owned()],
        });
    }

    fn give(&mut self, line: &str) {
        let blank = std::mem::take(&mut self.blank);
        if let Some(block) = self.blocks.last_mut() {
            block
                .lines
                .extend(std::iter::repeat_n(String::new(), blank));
            block.lines.push(line.to_owned());
        }
    }

    /// `[1]: https://…`, not shown by itself.
    fn is_address(&self, words: &str) -> bool {
        let named = words
            .strip_prefix('[')
            .and_then(|rest| rest.split_once("]: "));
        !self.open && named.is_some_and(|(name, to)| !name.is_empty() && !to.trim().is_empty())
    }

    fn starts_point(&self, words: &str) -> bool {
        let bullet = ["- ", "* ", "+ "]
            .iter()
            .any(|mark| words.starts_with(mark))
            || ["-", "*", "+"].contains(&words);
        let digits = words.len() - words.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let numbered = (1..=9).contains(&digits)
            && [". ", ") "]
                .iter()
                .any(|mark| words[digits..].starts_with(mark));
        // "It was in\n1998. A good year": a number inside a paragraph starts a list only from 1.
        let in_text = self.open && self.blank == 0 && self.kind() == Some(BlockKind::Text);
        bullet || (numbered && (!in_text || &words[..digits] == "1"))
    }
}

fn title_level(words: &str) -> Option<u8> {
    let level = words.len() - words.trim_start_matches('#').len();
    let rest = &words[level..];
    ((1..=6).contains(&level) && (rest.is_empty() || rest.starts_with(' '))).then_some(level as u8)
}

fn fence_start(words: &str) -> Option<String> {
    ['`', '~'].into_iter().find_map(|mark| {
        let length = words.len() - words.trim_start_matches(mark).len();
        // "``` a ``` b" on one line is no block.
        let opens = length >= 3 && !(mark == '`' && words[length..].contains('`'));
        opens.then(|| mark.to_string().repeat(length))
    })
}

fn fence_of(fence: &str) -> char {
    fence.chars().next().unwrap_or('`')
}

fn is_all(line: &str, mark: char) -> bool {
    !line.is_empty() && line.chars().all(|c| c == mark)
}

fn is_line(words: &str) -> bool {
    let marks: String = words.split_whitespace().collect();
    marks.len() >= 3 && ['-', '*', '_'].into_iter().any(|mark| is_all(&marks, mark))
}

fn is_table_rule(line: &str) -> bool {
    line.contains('-') && line.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut(text: &str) -> Vec<(BlockKind, String)> {
        let blocks = blocks(text, "Audit");
        blocks.into_iter().map(|b| (b.kind, b.text)).collect()
    }

    fn texts(text: &str) -> Vec<String> {
        blocks(text, "Audit").into_iter().map(|b| b.text).collect()
    }

    #[test]
    fn a_text_is_cut_where_a_reader_would_stop() {
        let text = "# Audit\n\nFirst line,\nsecond line.\n\n## Steps\n- one\n  - nested\n- two\n\n  \
                    more on two\n\nAfter the list.\n\n---\n\n1. a\n2. b\n";
        assert_eq!(
            cut(text),
            [
                (BlockKind::Text, "First line,\nsecond line.".into()),
                (BlockKind::Title(2), "## Steps".into()),
                (BlockKind::Point, "- one\n  - nested".into()),
                (BlockKind::Point, "- two\n\n  more on two".into()),
                (BlockKind::Text, "After the list.".into()),
                (BlockKind::Line, "---".into()),
                (BlockKind::Point, "1. a".into()),
                (BlockKind::Point, "2. b".into()),
            ]
        );
    }

    #[test]
    fn code_and_tables_stay_whole() {
        let text = "Before:\n```mermaid\npie\n\n# not a title\n```\nAfter.\n\n| a | b |\n|---|---|\n\
                    | 1 | 2 |\n| 3 | 4 |\n";
        assert_eq!(
            cut(text),
            [
                (BlockKind::Text, "Before:".into()),
                (
                    BlockKind::Code,
                    "```mermaid\npie\n\n# not a title\n```".into()
                ),
                (BlockKind::Text, "After.".into()),
                (
                    BlockKind::Table,
                    "| a | b |\n|---|---|\n| 1 | 2 |\n| 3 | 4 |".into()
                ),
            ]
        );
        let table = blocks("| a | b |\n|---|---|\n| 1 | 2 |\n| 3 | 4 |", "");
        let stops = table[0]
            .stops
            .iter()
            .map(|stop| &table[0].text[stop.clone()]);
        assert_eq!(
            stops.collect::<Vec<_>>(),
            ["| a | b |", "| 1 | 2 |", "| 3 | 4 |"]
        );
    }

    #[test]
    fn a_block_of_code_in_a_point_stays_with_it() {
        assert_eq!(
            texts("- run:\n  ```sh\n  ls\n\n  pwd\n  ```\n  then read\n- next"),
            [
                "- run:\n  ```sh\n  ls\n\n  pwd\n  ```\n  then read",
                "- next"
            ]
        );
        // Never closed: all that follows is code.
        assert_eq!(texts("```\na\n\n- b"), ["```\na\n\n- b"]);
    }

    #[test]
    fn the_title_of_the_document_is_not_said_twice() {
        assert_eq!(texts("# Audit\n\nText"), ["Text"]);
        assert_eq!(texts("# Another\n\nText"), ["# Another", "Text"]);
        assert_eq!(texts("Text\n\n# Audit"), ["Text", "# Audit"]);
        assert!(texts("").is_empty());
    }

    #[test]
    fn a_year_starts_no_list() {
        assert_eq!(
            texts("It was in\n1998. A year."),
            ["It was in\n1998. A year."]
        );
        assert_eq!(
            texts("Do:\n1. this\n2. that"),
            ["Do:", "1. this", "2. that"]
        );
    }

    #[test]
    fn a_link_keeps_the_address_written_at_the_end() {
        let found = texts("See [the page][1].\n\nNothing.\n\n[1]: https://example.org\n");
        assert_eq!(
            found,
            [
                "See [the page][1].\n\n[1]: https://example.org\n",
                "Nothing."
            ]
        );
        // What the keyboard selects does not hold the address.
        let block = &blocks("See [the page][1].\n\n[1]: https://example.org\n", "")[0];
        assert_eq!(&block.text[block.stops[0].clone()], "See [the page][1].");
    }

    #[test]
    fn a_block_gets_only_the_addresses_it_names() {
        let found = texts("[a][One], [two][]\n\n[b][2]\n\n[one]: x\n[two]: y\n[2]: z\n[one]: w\n");
        assert_eq!(
            found,
            [
                "[a][One], [two][]\n\n[one]: x\n[two]: y\n",
                "[b][2]\n\n[2]: z\n"
            ]
        );
    }

    #[test]
    fn many_links_to_a_long_address_do_not_copy_it_without_end() {
        let long = "a".repeat(200_000);
        let text = format!("[1]: {long}\n\n{}", "[x][1]\n\n".repeat(5_000));
        let blocks = blocks(&text, "");
        assert_eq!(blocks.len(), 5_000);
        let size: usize = blocks.iter().map(|b| b.text.len()).sum();
        assert!(size < 4 * text.len(), "{size}");
    }

    #[test]
    fn the_outline_has_the_first_two_levels() {
        let names = |text: &str| {
            let titles = outline(&blocks(text, "Audit"));
            titles.into_iter().map(|t| t.text).collect::<Vec<_>>()
        };
        assert_eq!(
            names(
                "# Audit\n## Why `loader.ts` **waits**\n### Detail\n## [Next](a.md) step ##\ntext"
            ),
            ["Why loader.ts waits", "Next step"]
        );
        assert_eq!(names("### Only\n#### Deep"), ["Only"]);
        assert_eq!(names("Risks\n---\n\ntext"), ["Risks"]);
        assert!(names("text").is_empty());
    }
}
