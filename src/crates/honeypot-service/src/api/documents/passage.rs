//! A passage of a document in the words of a message or of a point.
//!
//! A point has no place of its own yet: [`Passage::point`] is the only function that writes the
//! passage in its text.

/// What the human selected.
pub(super) struct Passage<'a> {
    pub document: &'a str,
    pub version: u32,
    pub quote: &'a str,
}

impl Passage<'_> {
    /// The words of the human first: they make the title of the point.
    pub fn point(&self, words: Option<&str>) -> String {
        let Self {
            document, version, ..
        } = self;
        let passage = match words {
            Some(words) => format!("{words}\n\n{}", quoted(self.quote)),
            None => self.quote.to_owned(),
        };
        format!("{passage}\n\n(document `{document}`, version {version})")
    }

    /// What the author reads.
    pub fn question(&self, words: &str) -> String {
        format!(
            "About this passage of the document `{}`, version {}:\n\n{}\n\n{words}",
            self.document,
            self.version,
            quoted(self.quote)
        )
    }
}

fn quoted(text: &str) -> String {
    let lines: Vec<String> = text
        .lines()
        .map(|line| format!("> {line}").trim_end().to_owned())
        .collect();
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_passage_stays_a_quote_on_every_line() {
        let passage = Passage {
            document: "audit",
            version: 2,
            quote: "The cache\n\nis never emptied.",
        };
        assert_eq!(
            passage.point(Some("Empty it")),
            "Empty it\n\n> The cache\n>\n> is never emptied.\n\n(document `audit`, version 2)"
        );
        assert!(passage.point(None).starts_with("The cache\n"));
        assert!(passage.question("Why?").ends_with("emptied.\n\nWhy?"));
    }
}
