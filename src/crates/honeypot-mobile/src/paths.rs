//! The folders of the PC are nobody's business on a phone: a sentence written by HoneyPot keeps
//! the last name of a path only. An address such as `/api/v1/users` is not a folder: it stays.

/// `cannot read C:\Users\me\repo\a.rs` becomes `cannot read a.rs`.
pub fn without_folders(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = next_path(rest) {
        let (before, path) = rest.split_at(start);
        out.push_str(before);
        let quote = before.chars().next_back().filter(|c| is_quote(*c));
        let end = path_end(path, quote);
        let (path, after) = path.split_at(end);
        out.push_str(last_name(path));
        rest = after;
    }
    out.push_str(rest);
    out
}

/// The last name of a path of the PC, or the text itself when it is not one.
pub fn last_name(path: &str) -> &str {
    let trimmed = path.trim_end_matches(['/', '\\']);
    trimmed
        .rsplit(['/', '\\'])
        .next()
        .filter(|name| !name.is_empty() && !name.ends_with(':'))
        .unwrap_or("…")
}

fn is_quote(c: char) -> bool {
    matches!(c, '"' | '\'' | '`' | '«' | '“')
}

/// Where a quoted path ends (its closing quote), or a bare one (the next blank).
fn path_end(path: &str, quote: Option<char>) -> usize {
    let closing = match quote {
        Some('«') => Some('»'),
        Some('“') => Some('”'),
        other => other,
    };
    if let Some(end) = closing.and_then(|closing| path.find(closing)) {
        return end;
    }
    let mut end = bare_end(path);
    // `C:\Users\Jean Dupont\plan.md`: the folder goes on after its space.
    while let Some(more) = after_space(path, end) {
        end = more;
    }
    // The full stop or the colon of the sentence is not part of the name.
    path[..end].trim_end_matches(['.', ':']).len().max(1)
}

fn bare_end(text: &str) -> usize {
    text.find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`' | ',' | ';' | ')' | '>'))
        .unwrap_or(text.len())
}

/// Words of a folder's name that hold spaces.
const WORDS: usize = 4;

/// Where the path goes on, when what stops it at `end` is a space inside the name of a folder:
/// a separator follows within a few words. When in doubt the path is longer: less is shown.
fn after_space(path: &str, end: usize) -> Option<usize> {
    let separator = if path.contains('\\') { '\\' } else { '/' };
    let last = path[..end].rsplit(separator).next().unwrap_or_default();
    if last.contains('.') || last.ends_with(':') {
        return None;
    }
    let mut at = end;
    for _ in 0..WORDS {
        let rest = path[at..].strip_prefix(' ')?;
        let word = &rest[..bare_end(rest)];
        if word.is_empty() || word.contains("://") || next_path(word) == Some(0) {
            return None;
        }
        at += 1 + word.len();
        if word.contains(separator) {
            return Some(at);
        }
    }
    None
}

/// Where the folders of a person are, on a system without drive letters. `/api/v1/users` is an
/// address, and `/usr/bin` says nothing about anybody.
const ROOTS: &[&str] = &["/home/", "/Users/", "/root/", "/mnt/", "/Volumes/"];

/// `/home/me`, or `/c/Users/me` as Git Bash writes it.
fn is_personal(path: &str) -> bool {
    let drive = path.as_bytes();
    let path = match drive {
        [b'/', letter, b'/', ..] if letter.is_ascii_alphabetic() => &path[2..],
        _ => path,
    };
    ROOTS.iter().any(|root| {
        path.strip_prefix(root)
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_alphanumeric()))
    })
}

fn next_path(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut before = None;
    for (at, c) in text.char_indices() {
        let starts_here = before.is_none_or(|b: char| !b.is_alphanumeric());
        let here = &bytes[at..];
        if starts_here {
            let drive = here.len() >= 3
                && here[0].is_ascii_alphabetic()
                && here[1] == b':'
                && matches!(here[2], b'\\' | b'/')
                // `a://` is an address.
                && here.get(3) != Some(&b'/');
            let share = here.starts_with(b"\\\\") && here.len() > 2 && here[2] != b'\\';
            // Never inside a longer path or an address.
            let root = !matches!(before, Some('/' | ':' | '.' | '*' | '~' | '_' | '-'))
                && is_personal(&text[at..]);
            if drive || share || root {
                return Some(at);
            }
        }
        before = Some(c);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_name_of_a_path_stays() {
        for (text, kept) in [
            (r"cannot read C:\Users\me\repo\a.rs", "cannot read a.rs"),
            (r"cannot read C:\Users\me\repo\a.rs.", "cannot read a.rs."),
            ("in D:/work/site: no branch", "in site: no branch"),
            (r#"in "C:\My work\the site" now"#, r#"in "the site" now"#),
            (r"on \\server\share\x", "on x"),
            ("at /home/me/repo, sorry", "at repo, sorry"),
            (r"C:\", "…"),
            ("in /c/Users/me/repo now", "in repo now"),
            (r"read C:\Users\Jean Dupont\data\plan.md", "read plan.md"),
            (
                r"C:\Users\Jean de la Tour\a.md, C:\Users\Jean de la Tour\b.md",
                "a.md, b.md",
            ),
            ("/home/jean dupont/x/plan.md is new", "plan.md is new"),
            (r"C:\work\site is dirty", "site is dirty"),
            (r"C:\work\a.rs or src\b.rs", r"a.rs or src\b.rs"),
        ] {
            assert_eq!(without_folders(text), kept, "{text}");
        }
    }

    #[test]
    fn the_rest_is_left_alone() {
        for text in [
            "Push and/or merge",
            "see https://github.com/a/b",
            "src/crates/a.rs",
            "GET /api",
            "GET /api/v1/users answers 404",
            "the route /home, then /users/me/settings",
            "run /usr/bin/env",
            "à 10:42",
            "",
        ] {
            assert_eq!(without_folders(text), text);
        }
    }
}
