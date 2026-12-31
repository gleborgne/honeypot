//! The text of a document, made safe for the phone: a link opens the web or a document of the same
//! task. Any other one (a file, a test, a picture of the project, an unknown scheme) keeps its
//! words and opens nothing.

use honeypot_core::TaskId;
use honeypot_core::pictures::{kept_file, with_addresses};
use honeypot_view::documents::{Target, link_passages, target};

use super::task::phone_images;
use crate::caller::is_name;

/// `document`: the one the text is from. `documents`: the names of all those of the task.
pub(super) fn document_text(
    task: &TaskId,
    document: &str,
    documents: &[&str],
    text: &str,
) -> String {
    let linked = link_passages(text, document, &[], documents);
    let safe = rewritten(&linked, &|url| address(task, documents, url));
    // A picture of the documents comes from the gateway.
    let safe = with_addresses(&safe, &|address| {
        kept_file(address).map(|file| format!("/api/images/document/{task}/{file}"))
    });
    phone_images(task, &safe)
}

/// The address of a link on the phone. `None`: it opens nothing there.
fn address(task: &TaskId, documents: &[&str], url: &str) -> Option<String> {
    let name = match target(url, documents)? {
        Target::Web(url) => return Some(url),
        Target::Document(name) | Target::Item { document: name, .. } => name,
        Target::File { .. } | Target::Test { .. } | Target::Image(_) => return None,
    };
    (is_name(&name) && documents.contains(&name.as_str()))
        .then(|| format!("#/tasks/{task}/documents/{}", percent(&name)))
}

/// A name inside a Markdown link: what would end it is written otherwise.
fn percent(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for byte in name.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Every `[words](url)` out of the code: with the address `of` gives, else its words alone.
/// Pictures are left as they are.
fn rewritten(text: &str, of: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut fence: Option<&str> = None;
    for line in text.split_inclusive('\n') {
        let start = line.trim_start();
        let mark = ["```", "~~~"].into_iter().find(|m| start.starts_with(m));
        match (fence, mark) {
            (None, Some(mark)) => fence = Some(mark),
            (Some(open), Some(mark)) if open == mark => fence = None,
            (None, None) => {
                line_rewritten(line, of, &mut out);
                continue;
            }
            _ => {}
        }
        out.push_str(line);
    }
    out
}

fn line_rewritten(line: &str, of: &dyn Fn(&str) -> Option<String>, out: &mut String) {
    let bytes = line.as_bytes();
    // Where each bracket still open is written in `out`, and whether it is a picture.
    let mut open: Vec<(usize, bool)> = Vec::new();
    let mut at = 0;
    while at < line.len() {
        let rest = &line[at..];
        let here = bytes[at];
        if here == b'`' {
            let ticks = rest.len() - rest.trim_start_matches('`').len();
            let after = &rest[ticks..];
            // The code goes to the next run of as many ticks.
            let long = match after.find(&rest[..ticks]) {
                Some(end) => ticks + end + ticks,
                None => ticks,
            };
            out.push_str(&rest[..long]);
            at += long;
            continue;
        }
        if here == b'\\' && rest.len() > 1 && rest.is_char_boundary(2) {
            out.push_str(&rest[..2]);
            at += 2;
            continue;
        }
        if here == b'[' {
            open.push((out.len(), at > 0 && bytes[at - 1] == b'!'));
        } else if here == b']' {
            let bracket = open.pop();
            let link = rest.strip_prefix("](").and_then(closed);
            if let (Some((from, false)), Some((inside, long))) = (bracket, link) {
                let url = inside.split_whitespace().next().unwrap_or_default();
                match of(url.trim_matches(['<', '>'])) {
                    Some(address) => out.push_str(&format!("]({address})")),
                    None => {
                        out.remove(from);
                    }
                }
                at += "](".len() + long;
                continue;
            }
        }
        let long = rest.chars().next().map_or(1, char::len_utf8);
        out.push_str(&rest[..long]);
        at += long;
    }
}

/// What is before the parenthesis that ends the link, and how long it is with it.
fn closed(rest: &str) -> Option<(&str, usize)> {
    let mut depth = 0;
    for (at, letter) in rest.char_indices() {
        match letter {
            '(' => depth += 1,
            ')' if depth == 0 => return Some((&rest[..at], at + 1)),
            ')' => depth -= 1,
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(text: &str) -> String {
        document_text(&"t-1".into(), "audit", &["audit", "le plan"], text)
    }

    #[test]
    fn a_link_opens_the_web_or_a_document_of_the_task() {
        assert_eq!(
            shown("[a](https://e.test/x_(y)) then [b](audit)"),
            "[a](https://e.test/x_(y)) then [b](#/tasks/t-1/documents/audit)"
        );
        assert_eq!(
            shown("See `audit`."),
            "See [`audit`](#/tasks/t-1/documents/audit)."
        );
    }

    #[test]
    fn any_other_link_keeps_its_words_and_opens_nothing() {
        for url in [
            "javascript:alert(1)",
            "data:text/html,x",
            "file:///c:/secret.txt",
            "#/chats/c",
            "//e.test",
            "/api/board",
            "../../secret",
            "src/menu.tsx:48",
            "other-document",
        ] {
            assert_eq!(shown(&format!("a [b *c*]({url}) d")), "a b *c* d", "{url}");
        }
        assert_eq!(shown("In `src/menu.tsx:48`."), "In `src/menu.tsx:48`.");
    }

    #[test]
    fn code_and_what_is_no_link_stay_as_written() {
        for text in [
            "`[a](x)` and ``b ` [c](y)``",
            "```\n[a](javascript:x)\n```\nend",
            r"\[a](b) é ] [ (",
            "- [ ] to do\n- [x] done",
            "[a](never closed",
        ] {
            assert_eq!(shown(text), text);
        }
    }

    #[test]
    fn a_picture_of_the_task_comes_from_the_gateway() {
        assert_eq!(
            shown("![before](attachments/a.png)"),
            "![before](/api/images/task/t-1/a.png)"
        );
        let file = format!("{}.png", "0a".repeat(16));
        assert_eq!(
            shown(&format!(
                "![after](pictures/{file}) `![a](pictures/{file})`"
            )),
            format!("![after](/api/images/document/t-1/{file}) `![a](pictures/{file})`")
        );
    }
}
