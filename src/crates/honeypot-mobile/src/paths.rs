//! The folders of the PC are nobody's business on a phone: a sentence written by HoneyPot keeps
//! the last name of a path only. A path with a drive letter, or on another machine
//! (`\\server\share`), is always one. `/home/v1/users` may be an address as well: it is a path
//! when it lies in one of the folders the service names, and stays whole otherwise.

use std::cell::{OnceCell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use honeypot_client::RemoteClient;

thread_local! {
    static HERE: RefCell<Option<Rc<Folders>>> = const { RefCell::new(None) };
}

/// The folders of the PC, asked for once, when a text holds what may be in one.
struct Folders {
    of: Arc<dyn RemoteClient>,
    /// Longest first. `None`: the PC did not say.
    known: OnceCell<Option<Vec<String>>>,
}

impl Folders {
    fn known(&self) -> Option<&[String]> {
        let known = self.known.get_or_init(|| match self.of.pc_folders() {
            Ok(folders) => Some(as_written(&folders)),
            Err(error) => {
                tracing::warn!(%error, "the folders of the PC are not known: all paths are cut");
                None
            }
        });
        known.as_deref()
    }
}

/// On this thread, until it is dropped, the texts lose the folders of the PC behind `of`.
#[must_use]
pub(crate) struct Hidden(Option<Rc<Folders>>);

pub(crate) fn hide_here(of: Arc<dyn RemoteClient>) -> Hidden {
    let folders = Rc::new(Folders {
        of,
        known: OnceCell::new(),
    });
    Hidden(HERE.with(|here| here.replace(Some(folders))))
}

impl Drop for Hidden {
    fn drop(&mut self) {
        HERE.with(|here| here.replace(self.0.take()));
    }
}

/// `folders` as they are written with slashes, longest first. `C:\Users\me` is `/c/Users/me` for
/// Git Bash, `/mnt/c/Users/me` for WSL and `/cygdrive/c/Users/me` for Cygwin.
fn as_written(folders: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for folder in folders {
        let folder = folder.trim_start_matches(r"\\?\").replace('\\', "/");
        let folder = folder.trim_end_matches('/');
        match folder.split_once(':') {
            Some((drive, rest)) if drive.len() == 1 && !rest.is_empty() => {
                let drive = drive.to_ascii_lowercase();
                for before in ["", "/mnt", "/cygdrive"] {
                    out.push(format!("{before}/{drive}{rest}"));
                }
            }
            // The root of the disk would hide everything.
            _ if folder.starts_with('/') => out.push(folder.to_owned()),
            _ => {}
        }
    }
    out.sort_by_key(|folder| std::cmp::Reverse(folder.len()));
    out.dedup();
    out
}

/// `cannot read C:\Users\me\repo\a.rs` becomes `cannot read a.rs`.
pub fn without_folders(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((start, folder)) = next_path(rest) {
        let (before, path) = rest.split_at(start);
        out.push_str(before);
        let quote = before.chars().next_back().filter(|c| is_quote(*c));
        let end = path_end(path, folder, quote);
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

/// Where a quoted path ends (its closing quote), or a bare one (the next blank). It starts with a
/// known folder of `folder` bytes, spaces included.
fn path_end(path: &str, folder: usize, quote: Option<char>) -> usize {
    let closing = match quote {
        Some('«') => Some('»'),
        Some('“') => Some('”'),
        other => other,
    };
    if let Some(end) = closing.and_then(|closing| path.find(closing)) {
        return end;
    }
    let mut end = folder + bare_end(&path[folder..]);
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
        // Another path, of this PC or not: `/home/me/repo or /home/v2/users`.
        let starts = word.trim_start_matches(['(', '[', '{']);
        let other = starts.starts_with('/') || next_path(starts).is_some_and(|(at, _)| at == 0);
        if word.is_empty() || word.contains("://") || other {
            return None;
        }
        at += 1 + word.len();
        if word.contains(separator) {
            return Some(at);
        }
    }
    None
}

/// The length of the known folder `path` starts with. When the PC did not say which ones it has,
/// every absolute path is taken for one: less is shown.
fn known_folder(path: &str) -> Option<usize> {
    let name = path.strip_prefix('/')?.chars().next()?;
    if !name.is_alphanumeric() && !matches!(name, '.' | '_') {
        return None;
    }
    let here = HERE.with(|here| here.borrow().clone());
    let Some(known) = here.as_deref().and_then(Folders::known) else {
        return Some(0);
    };
    let starts_with = |folder: &&String| {
        let same = path.get(..folder.len());
        // The case of a drive letter, and of a folder of Windows or macOS, says nothing.
        same.is_some_and(|same| same.eq_ignore_ascii_case(folder))
            && !path[folder.len()..].starts_with(is_in_name)
    };
    known.iter().find(starts_with).map(String::len)
}

/// `/home/me` is not the start of `/home/me2`, nor of `/home/me-too`.
fn is_in_name(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-')
}

/// Where the next path starts, and the length of the known folder it starts with.
fn next_path(text: &str) -> Option<(usize, usize)> {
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
            if drive || share {
                return Some((at, 0));
            }
            // Never inside a longer path. `file:///home/me` and `PATH=/bin:/home/me` are caught.
            if !matches!(before, Some('.' | '*' | '~' | '_' | '-'))
                && let Some(folder) = known_folder(&text[at..])
            {
                return Some((at, folder));
            }
        }
        before = Some(c);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_client::mock::MockClient;

    fn on_a_pc_with(folders: &[&str]) -> Hidden {
        let folders = folders.iter().map(|&folder| folder.to_owned()).collect();
        hide_here(Arc::new(MockClient::new().with_folders(folders)))
    }

    #[test]
    fn only_the_last_name_of_a_path_stays() {
        let _pc = on_a_pc_with(&[
            r"\\?\C:\Users\me",
            "/home/me/",
            "/home/jean dupont",
            "/srv/honeypot",
            "/tmp/.tmpX1/data",
        ]);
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
            ("in /home/jean dupont now", "in jean dupont now"),
            ("in /C/users/ME/repo now", "in repo now"),
            ("in /mnt/c/Users/me/repo now", "in repo now"),
            (
                "Look at the plan (/srv/honeypot/tasks/t1/plan.md), then answer",
                "Look at the plan (plan.md), then answer",
            ),
            (
                "Documents: /tmp/.tmpX1/data/a.md, /tmp/.tmpX1/data/b.md",
                "Documents: a.md, b.md",
            ),
            ("PATH=/bin:/home/me/bin", "PATH=/bin:bin"),
            ("see file:///home/me/a.md", "see file://a.md"),
            (r"C:\work\site is dirty", "site is dirty"),
            (
                "Use /home/me/repo or /home/v2/users?",
                "Use repo or /home/v2/users?",
            ),
            (
                "Use /home/me/repo (or (/home/v2/users)",
                "Use repo (or (/home/v2/users)",
            ),
            (r"Use C:\work\site or D:\x\b now", "Use site or b now"),
            (r"C:\work\a.rs or src\b.rs", r"a.rs or src\b.rs"),
        ] {
            assert_eq!(without_folders(text), kept, "{text}");
        }
    }

    #[test]
    fn the_rest_is_left_alone() {
        let _pc = on_a_pc_with(&["/home/me", "/", ""]);
        for text in [
            "/home/v1/users or /home/v2/users?",
            "GET /home/me2 and /home/me-too",
            "docs/home/me/a.md",
            "a / b, 1/2, </b>",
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

    #[test]
    fn a_pc_that_does_not_say_its_folders_shows_none() {
        // Nobody to ask on this thread.
        assert_eq!(
            without_folders("in /srv/x/plan.md, and/or"),
            "in plan.md, and/or"
        );
        let _pc = on_a_pc_with(&["/srv/x"]);
        assert_eq!(without_folders("in /opt/x/plan.md"), "in /opt/x/plan.md");
        {
            let _other = on_a_pc_with(&["/opt/x"]);
            assert_eq!(without_folders("in /opt/x/plan.md"), "in plan.md");
        }
        assert_eq!(without_folders("in /srv/x/plan.md"), "in plan.md");
    }
}
