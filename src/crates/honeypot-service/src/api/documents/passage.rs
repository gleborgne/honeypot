//! A passage of a document in the words of a message.

/// What the human selected.
pub(super) struct Passage<'a> {
    pub document: &'a str,
    pub version: u32,
    pub quote: &'a str,
}

impl Passage<'_> {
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

pub(super) fn quoted(text: &str) -> String {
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
            passage.question("Why?"),
            "About this passage of the document `audit`, version 2:\n\n> The cache\n>\n> is never \
             emptied.\n\nWhy?"
        );
    }
}
