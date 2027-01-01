//! Finding one's way in the files of a review: the file under the eyes, those the human marked as
//! read, and the words that changed inside a line.

use std::collections::HashSet;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::mem::discriminant;
use std::ops::Range;

use honeypot_client::{DiffData, DiffFile};

/// The file of a row, from the first row of each file.
pub fn file_of_row(starts: &[usize], row: usize) -> usize {
    starts
        .partition_point(|start| *start <= row)
        .saturating_sub(1)
}

/// The files the human marked as read. A file that changes again is to read again: what is kept is
/// the print of its changes, not its name.
#[derive(Debug, Default)]
pub struct ReadFiles {
    /// The files on screen, in their order.
    prints: Vec<u64>,
    read: HashSet<u64>,
}

impl ReadFiles {
    /// Other files are on screen. What was read stays known.
    pub fn show(&mut self, diff: &DiffData) {
        self.prints = diff.files.iter().map(print).collect();
    }

    pub fn is_read(&self, file: usize) -> bool {
        self.prints.get(file).is_some_and(|p| self.read.contains(p))
    }

    /// Marks a file as read, or takes the mark back. Gives whether it is read now.
    pub fn toggle(&mut self, file: usize) -> bool {
        let Some(print) = self.prints.get(file).copied() else {
            return false;
        };
        let now = self.read.insert(print);
        if !now {
            self.read.remove(&print);
        }
        now
    }

    /// The next file to read after this one, then from the top.
    pub fn next_unread(&self, file: usize) -> Option<usize> {
        let all = self.prints.len();
        (file + 1..all)
            .chain(0..file.min(all))
            .find(|n| !self.is_read(*n))
    }
}

fn print(file: &DiffFile) -> u64 {
    let mut print = DefaultHasher::new();
    (&file.repo, &file.path).hash(&mut print);
    for line in &file.lines {
        (discriminant(&line.kind), &line.text).hash(&mut print);
    }
    print.finish()
}

/// What differs between a removed line and the one that took its place, as whole words. `None` when
/// the two have too little in common: marking nearly everything would say nothing.
pub fn changed_words(old: &str, new: &str) -> Option<(Range<usize>, Range<usize>)> {
    if old == new {
        return None;
    }
    let same = |(a, b): &(char, char)| a == b;
    let head: usize = (old.chars().zip(new.chars()).take_while(same))
        .map(|(a, _)| a.len_utf8())
        .sum();
    let head = word_start(old, head).min(word_start(new, head));
    let (old_rest, new_rest) = (&old[head..], &new[head..]);
    let tail: usize = (old_rest.chars().rev().zip(new_rest.chars().rev()))
        .take_while(same)
        .map(|(a, _)| a.len_utf8())
        .sum();
    let end = |line: &str| line.len() - tail;
    // Back to the end of a word, the same way in both lines.
    let more = (word_end(old, end(old)) - end(old)).max(word_end(new, end(new)) - end(new));
    let (old_end, new_end) = (end(old) + more.min(tail), end(new) + more.min(tail));
    let kept = old[..head].trim().len() + old[old_end..].trim().len();
    let longest = old.trim().len().max(new.trim().len());
    (kept * 4 >= longest).then_some((head..old_end, head..new_end))
}

fn in_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `at`, or the start of the word it cuts.
fn word_start(line: &str, at: usize) -> usize {
    if !line[at..].starts_with(in_word) {
        return at;
    }
    line[..at].trim_end_matches(in_word).len()
}

/// `at`, or the end of the word it cuts.
fn word_end(line: &str, at: usize) -> usize {
    if !line[..at].ends_with(in_word) {
        return at;
    }
    line.len() - line[at..].trim_start_matches(in_word).len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_client::{DiffKind, DiffLine};

    fn file(path: &str, text: &str) -> DiffFile {
        DiffFile {
            repo: String::new(),
            path: path.into(),
            added: 1,
            removed: 0,
            lines: vec![DiffLine {
                kind: DiffKind::Added,
                old_no: None,
                new_no: Some(1),
                text: text.into(),
            }],
        }
    }

    fn diff(files: &[(&str, &str)]) -> DiffData {
        DiffData {
            files: files.iter().map(|(path, text)| file(path, text)).collect(),
        }
    }

    #[test]
    fn a_row_belongs_to_the_last_file_that_started() {
        let starts = [0, 5, 9];
        let files = [0, 4, 5, 8, 9, 40].map(|row| file_of_row(&starts, row));
        assert_eq!(files, [0, 0, 1, 1, 2, 2]);
        assert_eq!(file_of_row(&[], 3), 0);
    }

    #[test]
    fn reading_goes_to_the_next_file_left_then_from_the_top() {
        let mut read = ReadFiles::default();
        read.show(&diff(&[("a", "1"), ("b", "1"), ("c", "1")]));
        assert!(read.toggle(1));
        assert_eq!(read.next_unread(0), Some(2));
        assert!(read.toggle(2));
        assert_eq!(read.next_unread(2), Some(0));
        assert!(read.toggle(0));
        assert_eq!(read.next_unread(0), None);
        assert!(!read.toggle(0), "the mark is taken back");
        assert_eq!(read.next_unread(1), Some(0));
        assert!(!read.toggle(9), "no such file");
    }

    #[test]
    fn a_file_that_changes_again_is_to_read_again() {
        let mut read = ReadFiles::default();
        read.show(&diff(&[("a", "1"), ("b", "1")]));
        read.toggle(0);
        read.toggle(1);
        read.show(&diff(&[("b", "1"), ("a", "2")]));
        assert!(read.is_read(0));
        assert!(!read.is_read(1));
    }

    fn words<'a>(old: &'a str, new: &'a str) -> Option<(&'a str, &'a str)> {
        changed_words(old, new).map(|(a, b)| (&old[a], &new[b]))
    }

    #[test]
    fn the_words_that_changed_are_whole() {
        assert_eq!(
            words("let total = count_all();", "let total = count_some();"),
            Some(("count_all", "count_some"))
        );
        assert_eq!(
            words("    call(a, b);", "    call(a, b, c);"),
            Some(("", ", c"))
        );
        assert_eq!(
            words("a réglé = été;", "a réglé = île;"),
            Some(("été", "île"))
        );
        assert_eq!(
            words("let aaa = 1;", "let aaaa = 1;"),
            Some(("aaa", "aaaa"))
        );
    }

    #[test]
    fn lines_with_little_in_common_are_not_marked() {
        assert_eq!(words("return None;", "if let Some(x) = y {"), None);
        assert_eq!(words("same", "same"), None);
        assert_eq!(words("", "new"), None);
    }
}
