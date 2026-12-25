//! A Markdown file of a place: is it read as a page, where are its images, and how its text goes
//! to the editor and back without changing what the human did not touch.

use std::path::{Path, PathBuf};

/// Over this many bytes, a text shows as lines only: laying the page out would hang the window.
const LARGEST_PAGE: usize = 500_000;

pub fn is_markdown(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown"))
}

/// The file can be read as a page.
pub fn is_page(path: &str, text: &str) -> bool {
    is_markdown(path) && text.len() <= LARGEST_PAGE
}

/// The file can be written here. A file with unreadable bytes cannot: saving would lose them.
pub fn is_writable(path: &str, text: &str) -> bool {
    is_page(path, text) && !text.contains('\u{FFFD}')
}

/// The image `link` of the file `path` (relative to `place`). `None`: on the web, or outside of
/// the place.
pub fn local_image(place: &str, path: &str, link: &str) -> Option<PathBuf> {
    let link = link.split(['?', '#']).next().unwrap_or_default();
    if link.is_empty() || link.contains([':', '\\']) || link.starts_with("//") {
        return None;
    }
    let link = link.replace("%20", " ");
    // From the folder of the file, or from the top of the place.
    let mut parts: Vec<&str> = Vec::new();
    if !link.starts_with('/') {
        parts.extend(path.split('/'));
        parts.pop();
    }
    for part in link.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    let mut file = PathBuf::from(place);
    file.extend(parts);
    Some(file)
}

/// The same, when the file is there and really inside the place: a link of the disk may lead out.
pub fn image_here(place: &str, path: &str, link: &str) -> Option<PathBuf> {
    let file = local_image(place, path, link)?;
    let inside = file
        .canonicalize()
        .ok()?
        .starts_with(Path::new(place).canonicalize().ok()?);
    (inside && file.is_file()).then_some(file)
}

const BOM: char = '\u{FEFF}';

/// The text as the editor wants it: `\n` line ends, no byte order mark.
pub fn for_editor(text: &str) -> String {
    text.trim_start_matches(BOM).replace("\r\n", "\n")
}

/// What to write in the file: the text of the editor, with the byte order mark and the line ends
/// that `was`, the text of the file, has.
pub fn for_file(was: &str, written: &str) -> String {
    if for_editor(was) == written {
        return was.to_owned();
    }
    let written = written.replace("\r\n", "\n");
    let windows = was.matches("\r\n").count() * 2 > was.matches('\n').count();
    let written = if windows {
        written.replace('\n', "\r\n")
    } else {
        written
    };
    if was.starts_with(BOM) {
        format!("{BOM}{written}")
    } else {
        written
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_reasonable_markdown_file_is_a_page() {
        assert!(is_page("docs/README.md", "# A"));
        assert!(is_page("NOTES.Markdown", ""));
        assert!(!is_page("src/md", "# A"));
        assert!(!is_page("a.mdx", "# A"));
        assert!(!is_page("a.md", &"x".repeat(LARGEST_PAGE + 1)));
        assert!(is_writable("a.md", "é"));
        assert!(!is_writable("a.md", "\u{FFFD}"));
    }

    #[test]
    fn an_image_is_shown_only_when_it_is_there() {
        let place = std::env::temp_dir().join(format!("honeypot-image-{}", std::process::id()));
        std::fs::create_dir_all(place.join("docs")).unwrap();
        std::fs::write(place.join("docs/a.png"), "x").unwrap();
        let root = place.to_string_lossy();
        let shown = |link| image_here(&root, "docs/audit.md", link).is_some();
        let seen = ["a.png", "b.png", "../docs", "../../a.png"].map(shown);
        std::fs::remove_dir_all(&place).unwrap();
        assert_eq!(seen, [true, false, false, false]);
    }

    #[test]
    fn an_image_is_found_from_the_folder_of_the_file_and_never_outside_the_place() {
        let image = |link| local_image("/w", "docs/perf/audit.md", link);
        let at = |parts: &[&str]| {
            let mut path = PathBuf::from("/w");
            path.extend(parts);
            Some(path)
        };
        assert_eq!(image("a.png"), at(&["docs", "perf", "a.png"]));
        assert_eq!(
            image("./img/a%20b.png"),
            at(&["docs", "perf", "img", "a b.png"])
        );
        assert_eq!(image("../../a.png?raw=1"), at(&["a.png"]));
        assert_eq!(image("/public/a.png"), at(&["public", "a.png"]));
        for outside in [
            "../../../a.png",
            "https://example.com/a.png",
            "//server/share/a.png",
            "C:/a.png",
            "\\\\server\\a.png",
            "",
        ] {
            assert_eq!(image(outside), None, "{outside}");
        }
    }

    #[test]
    fn saving_keeps_the_line_ends_and_the_mark_of_the_file() {
        let was = "\u{FEFF}a\r\nb\r\n";
        assert_eq!(for_editor(was), "a\nb\n");
        assert_eq!(for_file(was, "a\nb\nc\n"), "\u{FEFF}a\r\nb\r\nc\r\n");
        assert_eq!(for_file("a\nb\n", "a\n"), "a\n");
        // Mixed line ends, untouched: the file keeps every byte.
        assert_eq!(for_file("a\r\nb\n", "a\nb\n"), "a\r\nb\n");
        assert_eq!(for_file("", "a\n"), "a\n");
    }
}
