//! What HoneyPot refuses in a text of a small job: a number or a file its source does not have,
//! a question nobody asked, too many words. A refused line is dropped, and why is logged.

use std::collections::HashSet;

use honeypot_core::batch::{BatchFacts, BatchNote};

use super::size::chars;

const MAX_LINE: usize = 200;
/// Most lines in one part of a note.
pub(super) const MAX_LINES: usize = 4;

/// A line that was dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Refused {
    pub line: String,
    pub why: &'static str,
}

/// What the source of a text holds: its numbers and its words.
pub(super) struct Ground {
    numbers: HashSet<String>,
    percents: HashSet<String>,
    words: HashSet<String>,
}

impl Ground {
    pub fn new(source: &str) -> Self {
        let (numbers, percents) = numbers(source);
        Self {
            numbers: numbers.into_iter().collect(),
            percents: percents.into_iter().collect(),
            words: words(source).map(str::to_lowercase).collect(),
        }
    }

    /// The counts HoneyPot made: a note may repeat them.
    pub fn with_facts(mut self, facts: &BatchFacts) -> Self {
        let tests = facts.tests.iter().flat_map(|t| [t.count, t.failed]);
        let counts = tests
            .flatten()
            .chain(facts.files.map(|f| f.count))
            .chain(facts.items.iter().map(|i| i.count))
            .chain(facts.points.iter().copied())
            .chain(facts.documents.iter().map(|d| d.version));
        self.numbers.extend(counts.map(|n| n.to_string()));
        self
    }

    /// Why this line cannot stay.
    fn refuses(&self, line: &str) -> Option<&'static str> {
        if chars(line) > MAX_LINE {
            return Some("too long");
        }
        self.invents(line)
    }

    /// What a text says that its source does not.
    pub fn invents(&self, text: &str) -> Option<&'static str> {
        let (numbers, percents) = numbers(text);
        if percents.iter().any(|p| !self.percents.contains(p)) {
            return Some("a percentage that is not in the source");
        }
        if numbers.iter().any(|n| !self.numbers.contains(n)) {
            return Some("a number that is not in the source");
        }
        let files = words(text).filter(|word| is_file(word));
        if files.into_iter().any(|file| !self.has(file)) {
            return Some("a file that is not in the source");
        }
        None
    }

    fn has(&self, file: &str) -> bool {
        let file = file.to_lowercase().replace('\\', "/");
        let end = format!("/{file}");
        let mut words = self.words.iter().map(|w| w.replace('\\', "/"));
        words.any(|word| word == file || word.ends_with(&end))
    }

    /// The lines that stay, `max` at most.
    pub fn lines(&self, lines: Vec<String>, max: usize, out: &mut Vec<Refused>) -> Vec<String> {
        let mut kept: Vec<String> = Vec::new();
        for line in lines {
            let line = line.trim().trim_start_matches(['-', '*', '•']).trim();
            let line = line.replace(['\n', '\r'], " ");
            if line.is_empty() {
                continue;
            }
            let why = self
                .refuses(&line)
                .or((kept.len() >= max).then_some("too many lines"));
            match why {
                Some(why) => out.push(Refused { line, why }),
                None => kept.push(line),
            }
        }
        kept
    }

    /// The note without the lines that cannot stay. `asks`: an agent asks something in its last
    /// messages. `None`: nothing is left of what was done.
    pub fn note(&self, note: BatchNote, asks: bool, out: &mut Vec<Refused>) -> Option<BatchNote> {
        let mut decide = self.lines(note.decide, MAX_LINES, out);
        if !asks {
            let made_up = decide.drain(..).map(|line| Refused {
                line,
                why: "a question no agent asks",
            });
            out.extend(made_up);
        }
        let done = self.lines(note.done, MAX_LINES, out);
        let left = self.lines(note.left, MAX_LINES, out);
        let now = self.lines(note.now.into_iter().collect(), 1, out).pop();
        (!done.is_empty()).then_some(BatchNote {
            focus: None,
            done,
            left,
            decide,
            now,
        })
    }
}

/// The numbers of a text, digits only, and those that are percentages.
fn numbers(text: &str) -> (Vec<String>, Vec<String>) {
    let (mut numbers, mut percents) = (Vec::new(), Vec::new());
    let mut rest = text;
    while let Some(start) = rest.find(|c: char| c.is_ascii_digit()) {
        rest = &rest[start..];
        let end = rest.find(|c: char| !c.is_ascii_digit());
        let (number, after) = rest.split_at(end.unwrap_or(rest.len()));
        let next = after.trim_start().to_lowercase();
        if ["%", "pour cent", "percent", "per cent"]
            .iter()
            .any(|sign| next.starts_with(sign))
        {
            percents.push(number.to_owned());
        }
        numbers.push(number.to_owned());
        rest = after;
    }
    (numbers, percents)
}

/// The words of a text, without the signs around them.
fn words(text: &str) -> impl Iterator<Item = &str> {
    let cuts = |c: char| c.is_whitespace() || "\"'`’«»“”()[]{}<>,;:|*".contains(c);
    text.split(cuts)
        .map(|word| word.trim_end_matches(['.', '!', '?', '…']))
        .filter(|word| !word.is_empty())
}

/// `src/a.rs`, `a.rs`, `.env`, `docs/`.
fn is_file(word: &str) -> bool {
    const NOT_FILES: [&str; 6] = ["et/ou", "and/or", "e.g", "i.e", "p.ex", "n/a"];
    if NOT_FILES.contains(&word.to_lowercase().as_str()) || !word.chars().any(char::is_alphabetic) {
        return false;
    }
    if word.contains(['/', '\\']) {
        return true;
    }
    word.rsplit_once('.').is_some_and(|(_, end)| {
        let short = (1..=8).contains(&end.len());
        let plain = end.chars().all(|c| c.is_ascii_alphanumeric());
        // "Fini.Reste": a space is missing, it is no file.
        let sentence = end.starts_with(|c: char| c.is_ascii_uppercase())
            && end.chars().skip(1).any(|c| c.is_ascii_lowercase());
        short && plain && !sentence && end.chars().any(|c| c.is_ascii_alphabetic())
    })
}

/// Says in the log what was dropped.
pub(super) fn log(what: &str, refused: &[Refused]) {
    for Refused { line, why } in refused {
        tracing::info!(what, why, line, "a line of the concierge was dropped");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "I changed `src/cache.rs` and 14 pages. The home page is 30 % faster. \
                          Version 2.15 is out.";

    fn why(line: &str) -> Option<&'static str> {
        Ground::new(SOURCE).refuses(line)
    }

    #[test]
    fn a_line_from_the_source_stays() {
        for line in [
            "Les 14 pages sont en cache.",
            "La page d'accueil est 30% plus rapide.",
            "30 pour cent de mieux.",
            "Le fichier cache.rs est prêt.",
            "SRC\\cache.rs is ready",
            "Version 2.15.",
            "Deux pages et/ou 14 images, e.g. the logo.",
            "C'est fini.Reste la page.",
        ] {
            assert_eq!(why(line), None, "{line}");
        }
    }

    #[test]
    fn an_invented_number_or_file_goes() {
        for (line, reason) in [
            ("Les 16 pages sont en cache.", "a number"),
            ("4 pages, 140 images.", "a number"),
            ("9 tests passed.", "a number"),
            ("Version 2.4.", "a number"),
            ("14 % plus rapide.", "a percentage"),
            ("5 percent faster", "a percentage"),
            ("Le fichier pages.rs est prêt.", "a file"),
            ("Voir src/pages", "a file"),
            ("che.rs est prêt", "a file"),
            ("Tout est dans `.env`.", "a file"),
        ] {
            assert!(
                why(line).is_some_and(|w| w.starts_with(reason)),
                "{line}: {:?}",
                why(line)
            );
        }
        assert_eq!(why(&"a".repeat(201)), Some("too long"));
    }

    #[test]
    fn the_counts_of_honeypot_are_known() {
        let facts = BatchFacts {
            points: vec![27],
            ..BatchFacts::default()
        };
        let ground = Ground::new(SOURCE).with_facts(&facts);
        assert_eq!(ground.refuses("Le point 27 est traité."), None);
    }

    fn note(done: &[&str], decide: &[&str]) -> BatchNote {
        let owned = |lines: &[&str]| lines.iter().map(|l| (*l).to_owned()).collect();
        BatchNote {
            focus: None,
            done: owned(done),
            left: Vec::new(),
            decide: owned(decide),
            now: Some("- The cache works.".to_owned()),
        }
    }

    #[test]
    fn a_refused_line_goes_and_the_others_stay() {
        let mut out = Vec::new();
        let ground = Ground::new(SOURCE);
        let raw = note(&["- Done.", "99 tests pass."], &["Which one?"]);
        let kept = ground.note(raw, false, &mut out).unwrap();
        assert_eq!(kept.done, ["Done."]);
        assert!(kept.decide.is_empty());
        assert_eq!(kept.now.as_deref(), Some("The cache works."));
        assert_eq!(out.len(), 2);
        let kept = ground.note(note(&["Done."], &["Which one?"]), true, &mut out);
        assert_eq!(kept.unwrap().decide, ["Which one?"]);
    }

    #[test]
    fn at_most_four_lines_and_no_note_without_a_line_done() {
        let mut out = Vec::new();
        let ground = Ground::new(SOURCE);
        let kept = ground.note(note(&["a", "b", "c", "d", "e"], &[]), false, &mut out);
        assert_eq!(kept.unwrap().done, ["a", "b", "c", "d"]);
        assert_eq!(out[0].why, "too many lines");
        assert_eq!(ground.note(note(&["77"], &[]), false, &mut out), None);
    }
}
