//! The pictures a Markdown text shows: where each one is written, and the names of those kept with
//! the documents of a task.

use std::ops::Range;

/// Where the pictures of the documents are, beside them: `![menu](pictures/0a1b….png)`.
pub const KEPT: &str = "pictures/";

/// One `![words](address)` of a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PictureLink {
    /// The address in the text, with the `<>` around it when it has them.
    pub at: Range<usize>,
}

impl PictureLink {
    pub fn address<'a>(&self, text: &'a str) -> &'a str {
        let written = &text[self.at.clone()];
        let inside = written.strip_prefix('<').and_then(|w| w.strip_suffix('>'));
        inside.unwrap_or(written)
    }
}

/// The file of a picture kept with the documents. `None`: another address.
pub fn kept_file(address: &str) -> Option<&str> {
    address.strip_prefix(KEPT).filter(|file| is_kept_name(file))
}

/// A name HoneyPot gives: the start of a hash and an extension.
pub fn is_kept_name(file: &str) -> bool {
    file.split_once('.').is_some_and(|(stem, extension)| {
        stem.len() == 32
            && stem.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            && matches!(extension, "png" | "jpg" | "gif" | "webp")
    })
}

/// The extension and the media type of a picture, read in its first bytes: a name proves nothing.
pub fn kind_of(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    match bytes {
        [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', ..] => Some(("png", "image/png")),
        [0xff, 0xd8, 0xff, ..] => Some(("jpg", "image/jpeg")),
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Some(("gif", "image/gif")),
        _ if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") => {
            Some(("webp", "image/webp"))
        }
        _ => None,
    }
}

/// The media type of a kept picture, from its name.
pub fn media_type(file: &str) -> &'static str {
    match file.rsplit('.').next() {
        Some("jpg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        _ => "image/png",
    }
}

/// Every picture of `text`, out of its code.
pub fn picture_links(text: &str) -> Vec<PictureLink> {
    let mut out = Vec::new();
    // What closes the open block of code.
    let mut fence: Option<(char, usize)> = None;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let words = line.trim_start_matches([' ', '\t', '>']).trim_end();
        let mark = words.chars().next().filter(|c| matches!(c, '`' | '~'));
        let long = mark.map_or(0, |mark| words.len() - words.trim_start_matches(mark).len());
        match (fence, mark) {
            (None, Some(mark)) if long >= 3 && !words[long..].contains(mark) => {
                fence = Some((mark, long));
            }
            (Some((open, least)), Some(mark))
                if mark == open && long >= least && words.len() == long =>
            {
                fence = None;
            }
            (None, _) => in_line(line, offset, &mut out),
            _ => {}
        }
        offset += line.len();
    }
    out
}

fn in_line(line: &str, offset: usize, out: &mut Vec<PictureLink>) {
    let mut at = 0;
    while let Some(here) = line[at..].find(['`', '\\', '!']) {
        at += here;
        let rest = &line[at..];
        if rest.starts_with('`') {
            let ticks = rest.len() - rest.trim_start_matches('`').len();
            // The code goes to the next run of as many ticks.
            let end = rest[ticks..].find(&rest[..ticks]);
            at += end.map_or(ticks, |end| ticks + end + ticks);
        } else if let Some(escaped) = rest.strip_prefix('\\') {
            at += 1 + escaped.chars().next().map_or(0, char::len_utf8);
        } else if let Some(address) = address_in(rest) {
            let end = address.end;
            out.push(PictureLink {
                at: offset + at + address.start..offset + at + address.end,
            });
            at += end;
        } else {
            at += 1;
        }
    }
}

/// Where the address is in a text that starts with `![words](address`.
fn address_in(rest: &str) -> Option<Range<usize>> {
    let mut depth = 0;
    let words = rest.strip_prefix("![")?;
    let close = words.char_indices().find_map(|(at, c)| {
        match c {
            '[' => depth += 1,
            ']' if depth == 0 => return Some(at),
            ']' => depth -= 1,
            _ => {}
        }
        None
    })?;
    let after = words[close..].strip_prefix("](")?;
    let written = after.trim_start();
    let start = rest.len() - written.len();
    let long = if written.starts_with('<') {
        written.find('>')? + 1
    } else {
        let mut depth = 0;
        written.char_indices().find_map(|(at, c)| {
            match c {
                '(' => depth += 1,
                ')' if depth == 0 => return Some(at),
                ')' => depth -= 1,
                _ if c.is_whitespace() => return Some(at),
                _ => {}
            }
            None
        })?
    };
    (long > 0).then_some(start..start + long)
}

/// `text` with another address for the pictures `of` answers for.
pub fn with_addresses(text: &str, of: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for link in picture_links(text) {
        if let Some(address) = of(link.address(text)) {
            out.push_str(&text[done..link.at.start]);
            out.push_str(&address);
            done = link.at.end;
        }
    }
    out.push_str(&text[done..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addresses(text: &str) -> Vec<&str> {
        let links = picture_links(text);
        links.iter().map(|link| link.address(text)).collect()
    }

    #[test]
    fn every_way_to_write_a_picture_is_found() {
        assert_eq!(
            addresses("été ![menu](a.png) ![](b.png)"),
            ["a.png", "b.png"]
        );
        assert_eq!(addresses("![a [b]](<my menu.png>)"), ["my menu.png"]);
        assert_eq!(addresses("![a](x(1).png \"title\")"), ["x(1).png"]);
        assert_eq!(addresses("[![a](a.png)](https://e.test)"), ["a.png"]);
        assert_eq!(
            addresses("| ![a](a.png) | ![b](b.png) |"),
            ["a.png", "b.png"]
        );
    }

    #[test]
    fn code_shows_no_picture() {
        for text in [
            "`![a](a.png)`",
            "```md\n![a](a.png)\n```",
            "> ~~~\n> ![a](a.png)\n> ~~~",
            "\\![a](a.png)",
            "[a](a.png)",
            "![a]",
            "![a](",
            "![a]()",
        ] {
            assert!(addresses(text).is_empty(), "{text}");
        }
        assert_eq!(addresses("```\nx\n```\n![a](a.png)"), ["a.png"]);
    }

    #[test]
    fn an_address_is_replaced_in_its_place() {
        let of = |address: &str| (address == "a b.png").then(|| "pictures/x.png".to_owned());
        assert_eq!(
            with_addresses("1 ![é](<a b.png> \"t\") 2 ![c](c.png)", &of),
            "1 ![é](pictures/x.png \"t\") 2 ![c](c.png)"
        );
    }

    #[test]
    fn only_a_name_of_honeypot_is_a_kept_picture() {
        let name = format!("{}.png", "0a".repeat(16));
        assert_eq!(kept_file(&format!("pictures/{name}")), Some(name.as_str()));
        for other in ["pictures/a.png", "pictures/../x", &name, "x/pictures/a.png"] {
            assert_eq!(kept_file(other), None, "{other}");
        }
        assert!(!is_kept_name(&format!("{}.svg", "0a".repeat(16))));
    }
}
