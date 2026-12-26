//! Where a point was written, and where that place is now.

use crate::{PlaceLines, PointPlace};

/// Longest excerpt kept with a point, in characters.
pub const MAX_EXCERPT_CHARS: usize = 400;
/// Longest name, path or section kept with a point, in characters.
const MAX_NAME_CHARS: usize = 1_000;

/// Where a place is in the text of today.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relocated {
    Same(PlaceLines),
    Moved(PlaceLines),
    /// Its words are gone, or found several times: nobody can say which one it was.
    Lost,
}

impl PointPlace {
    pub fn excerpt(&self) -> &str {
        match self {
            Self::Code { excerpt, .. }
            | Self::Message { excerpt, .. }
            | Self::Document { excerpt, .. }
            | Self::Terminal { excerpt } => excerpt,
        }
    }

    /// The same place, its excerpt cut to what is kept. `None` when it says nothing usable: lines
    /// that run backwards, or a name longer than any name.
    pub fn bounded(mut self) -> Option<Self> {
        let long = |text: &str| text.chars().count() > MAX_NAME_CHARS;
        let maybe_long = |text: &Option<String>| text.as_deref().is_some_and(long);
        let refused = match &self {
            Self::Code {
                repo,
                path,
                revision,
                lines,
                ..
            } => {
                path.trim().is_empty()
                    || long(path)
                    || maybe_long(repo)
                    || maybe_long(revision)
                    || lines.start == 0
                    || lines.end < lines.start
            }
            Self::Message { entry, .. } => entry.trim().is_empty() || long(entry),
            Self::Document { name, section, .. } => {
                name.trim().is_empty() || long(name) || maybe_long(section)
            }
            Self::Terminal { .. } => false,
        };
        if refused {
            return None;
        }
        let (Self::Code { excerpt, .. }
        | Self::Message { excerpt, .. }
        | Self::Document { excerpt, .. }
        | Self::Terminal { excerpt }) = &mut self;
        if let Some((end, _)) = excerpt.char_indices().nth(MAX_EXCERPT_CHARS) {
            excerpt.truncate(end);
        }
        Some(self)
    }
}

/// Where `place` is in `text`: at its lines when they still say the same, else where its excerpt
/// is, when it is found once.
pub fn relocate(text: &str, place: &PointPlace) -> Relocated {
    let excerpt: Vec<&str> = place.excerpt().trim().lines().map(str::trim).collect();
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let cut = place.excerpt().chars().count() >= MAX_EXCERPT_CHARS;
    let part_of_line = !matches!(place, PointPlace::Code { .. });
    let matches_at = |at: usize| reads(&lines, at, &excerpt, cut, part_of_line);

    if let PointPlace::Code { lines: known, .. } = place {
        // The excerpt may start after blank lines the human selected.
        let height = known.end.saturating_sub(known.start) as usize;
        let start = known.start.saturating_sub(1) as usize;
        let same = match excerpt.is_empty() {
            true => (known.end as usize) <= lines.len(),
            false => (start..=start + height).any(|at| {
                matches_at(at)
                    && (start..at).all(|before| lines.get(before).is_some_and(|l| l.is_empty()))
            }),
        };
        if same {
            return Relocated::Same(*known);
        }
    }
    if excerpt.is_empty() {
        return Relocated::Lost;
    }
    let mut found = (0..lines.len()).filter(|at| matches_at(*at));
    let (Some(at), None) = (found.next(), found.next()) else {
        return Relocated::Lost;
    };
    let height = match place {
        PointPlace::Code { lines, .. } => lines.end.saturating_sub(lines.start),
        _ => excerpt.len() as u32 - 1,
    };
    let start = at as u32 + 1;
    let now = PlaceLines {
        start,
        end: (start + height).min(lines.len() as u32),
    };
    match place {
        PointPlace::Code { .. } => Relocated::Moved(now),
        // It never had lines: found is all there is to say.
        _ => Relocated::Same(now),
    }
}

/// Whether `excerpt` is what `lines` say from `at`. `cut`: its last line may be the start of a
/// longer one. `part`: it was selected in a sentence, not line by line.
fn reads(lines: &[&str], at: usize, excerpt: &[&str], cut: bool, part: bool) -> bool {
    let last = excerpt.len().saturating_sub(1);
    excerpt.iter().enumerate().all(|(n, words)| {
        let Some(line) = lines.get(at + n) else {
            return false;
        };
        match (n == 0, n == last) {
            (true, true) if part => line.contains(words),
            (true, false) if part => line.ends_with(words),
            (false, true) if part || cut => line.starts_with(words),
            (true, true) if cut => line.starts_with(words),
            _ => line == words,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NoteSide;

    fn code(start: u32, end: u32, excerpt: &str) -> PointPlace {
        PointPlace::Code {
            repo: None,
            path: "src/menu.rs".into(),
            revision: None,
            side: NoteSide::New,
            lines: PlaceLines { start, end },
            excerpt: excerpt.into(),
        }
    }

    fn at(start: u32, end: u32) -> PlaceLines {
        PlaceLines { start, end }
    }

    const FILE: &str = "fn open() {\n    load();\n}\n\nfn close() {\n    save();\n}\n";

    #[test]
    fn a_place_in_code_is_followed_by_its_words() {
        let place = code(5, 6, "fn close() {\n    save();");
        assert_eq!(relocate(FILE, &place), Relocated::Same(at(5, 6)));
        // Re-indented: the same words.
        let text = FILE.replace("    ", "\t");
        assert_eq!(relocate(&text, &place), Relocated::Same(at(5, 6)));
        let text = format!("// New\n// lines\n{FILE}");
        assert_eq!(relocate(&text, &place), Relocated::Moved(at(7, 8)));
        assert_eq!(
            relocate("fn open() {}\n", &place),
            Relocated::Lost,
            "its words are gone"
        );
    }

    #[test]
    fn words_found_twice_say_nothing_but_the_first_lines_do() {
        let place = code(3, 3, "}");
        assert_eq!(relocate(FILE, &place), Relocated::Same(at(3, 3)));
        let moved = format!("// New\n{FILE}");
        assert_eq!(relocate(&moved, &place), Relocated::Lost);
        assert_eq!(relocate("", &place), Relocated::Lost);
        // A selection of blank lines.
        assert_eq!(relocate(FILE, &code(4, 4, "")), Relocated::Same(at(4, 4)));
        assert_eq!(relocate("a", &code(4, 4, "")), Relocated::Lost);
        // It starts with a blank line.
        let place = code(4, 5, "\nfn close() {");
        assert_eq!(relocate(FILE, &place), Relocated::Same(at(4, 5)));
    }

    #[test]
    fn an_excerpt_that_was_cut_still_finds_its_place() {
        let long = format!("let words = \"{}\";", "é".repeat(600));
        let place = code(1, 1, &long).bounded().unwrap();
        assert_eq!(place.excerpt().chars().count(), MAX_EXCERPT_CHARS);
        let text = format!("// New\n{long}\n");
        assert_eq!(relocate(&text, &place), Relocated::Moved(at(2, 2)));
    }

    #[test]
    fn a_passage_of_a_document_is_part_of_a_line() {
        let place = PointPlace::Document {
            name: "audit".into(),
            version: 1,
            section: None,
            excerpt: "slow menu".into(),
        };
        let text = "# Audit\n\nThe slow menu is a problem.\n";
        assert_eq!(relocate(text, &place), Relocated::Same(at(3, 3)));
        assert_eq!(relocate("# Audit\n", &place), Relocated::Lost);
    }

    #[test]
    fn a_place_that_makes_no_sense_is_refused() {
        assert!(code(0, 1, "a").bounded().is_none());
        assert!(code(3, 2, "a").bounded().is_none());
        assert!(code(3, 3, "a").bounded().is_some());
        let nameless = PointPlace::Message {
            entry: " ".into(),
            excerpt: "a".into(),
        };
        assert!(nameless.bounded().is_none());
    }
}
