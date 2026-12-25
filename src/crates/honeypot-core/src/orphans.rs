//! The Markdown files an agent wrote and never published: a result nobody would find.

use std::collections::BTreeSet;

/// Most files proposed at once.
pub const MAX_ORPHANS: usize = 20;

/// A Markdown file an agent wrote, as its folder shows it now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrittenMarkdown {
    /// Its path in the workspace, with `/`: what the human reads, and what names it.
    pub path: String,
    /// The last commit of the repository has it: it is a document of the project.
    pub followed: bool,
    /// A document of the task has the same text, or its name.
    pub published: bool,
}

/// The files to propose, each once, in the order of their paths.
pub fn orphans(written: &[WrittenMarkdown], ignored: &BTreeSet<String>) -> Vec<String> {
    let found: BTreeSet<&String> = written
        .iter()
        .filter(|f| is_markdown(&f.path) && !f.followed && !f.published)
        .map(|f| &f.path)
        .filter(|path| !ignored.contains(*path))
        .collect();
    found.into_iter().take(MAX_ORPHANS).cloned().collect()
}

pub fn is_markdown(path: &str) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    name.rsplit_once('.')
        .is_some_and(|(stem, end)| !stem.is_empty() && end.eq_ignore_ascii_case("md"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, followed: bool, published: bool) -> WrittenMarkdown {
        WrittenMarkdown {
            path: path.into(),
            followed,
            published,
        }
    }

    #[test]
    fn only_new_markdown_nobody_published_nor_ignored_is_proposed() {
        let written = [
            file("notes/b.md", false, false),
            file("notes/b.md", false, false),
            file("a.MD", false, false),
            file("README.md", true, false),
            file("audit.md", false, true),
            file("src/main.rs", false, false),
            file(".md", false, false),
            file("old.md", false, false),
        ];
        let ignored = BTreeSet::from(["old.md".to_owned()]);
        assert_eq!(orphans(&written, &ignored), ["a.MD", "notes/b.md"]);
    }

    #[test]
    fn the_list_is_bounded() {
        let written: Vec<_> = (0..50)
            .map(|n| file(&format!("{n}.md"), false, false))
            .collect();
        assert_eq!(orphans(&written, &BTreeSet::new()).len(), MAX_ORPHANS);
    }
}
