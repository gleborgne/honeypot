//! The documents of the task an answer names: "published as `plan-reader`" opens the plan.

use std::borrow::Cow;

/// The links this module writes.
const SCHEME: &str = "hp-document:";

/// `text` (Markdown) with a link on each document of `names` written as code: `plan`, `plan.md`,
/// or one of its points, `plan#P2`. A name without the code marks stays text: "plan" is a word.
pub fn link_documents<'a>(text: &'a str, names: &[&str]) -> Cow<'a, str> {
    if names.is_empty() {
        return Cow::Borrowed(text);
    }
    link_code(text, &|written| {
        named(written, names).map(|name| format!("{SCHEME}{name}"))
    })
}

/// `text` (Markdown) with a link on each code `url` knows. Blocks of code and links stay as they are.
pub(crate) fn link_code<'a>(text: &'a str, url: &dyn Fn(&str) -> Option<String>) -> Cow<'a, str> {
    if !text.contains('`') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut fence: Option<&str> = None;
    for line in text.split_inclusive('\n') {
        let start = line.trim_start();
        let mark = ["```", "~~~"].into_iter().find(|m| start.starts_with(m));
        match (fence, mark) {
            (None, Some(mark)) => fence = Some(mark),
            (Some(open), Some(mark)) if open == mark => fence = None,
            (None, None) => {
                link_line(line, url, &mut out);
                continue;
            }
            _ => {}
        }
        out.push_str(line);
    }
    if out == text {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(out)
    }
}

/// The document a link opens: one written by [`link_documents`], or the file of a document.
pub fn linked_document<'n>(url: &str, names: &[&'n str]) -> Option<&'n str> {
    if let Some(name) = url.strip_prefix(SCHEME) {
        return names.iter().copied().find(|known| *known == name);
    }
    if url.contains("://") {
        return None;
    }
    named(url.rsplit(['/', '\\']).next()?, names)
}

fn named<'n>(written: &str, names: &[&'n str]) -> Option<&'n str> {
    let name = written.split_once('#').map_or(written, |(name, _)| name);
    let name = name.strip_suffix(".md").unwrap_or(name);
    names.iter().copied().find(|known| *known == name)
}

fn link_line(line: &str, url: &dyn Fn(&str) -> Option<String>, out: &mut String) {
    let mut rest = line;
    while let Some(at) = rest.find('`') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let ticks = rest.len() - rest.trim_start_matches('`').len();
        let (mark, inside) = rest.split_at(ticks);
        let Some(end) = closing(inside, ticks) else {
            // No code here: the marks are text.
            out.push_str(mark);
            rest = inside;
            continue;
        };
        let after = &inside[end + ticks..];
        let code = &rest[..ticks + end + ticks];
        match url(inside[..end].trim()).filter(|_| !in_a_link(after)) {
            Some(url) => out.push_str(&format!("[{code}]({url})")),
            None => out.push_str(code),
        }
        rest = after;
    }
    out.push_str(rest);
}

/// Where the code ends: the next run of exactly as many marks.
fn closing(inside: &str, ticks: usize) -> Option<usize> {
    let mut at = 0;
    while let Some(found) = inside[at..].find('`') {
        let start = at + found;
        let run = inside[start..].len() - inside[start..].trim_start_matches('`').len();
        if run == ticks {
            return Some(start);
        }
        at = start + run;
    }
    None
}

/// The code stands in the words of a link: `[see `plan`](…)`.
fn in_a_link(after: &str) -> bool {
    after
        .find(['[', ']'])
        .is_some_and(|at| after[at..].starts_with("]("))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: [&str; 2] = ["plan-reader", "audit"];

    fn linked(text: &str) -> String {
        link_documents(text, &NAMES).into_owned()
    }

    #[test]
    fn a_document_written_as_code_is_a_link() {
        assert_eq!(
            linked("Published as `plan-reader`. See `audit#F2` and `audit.md`."),
            "Published as [`plan-reader`](hp-document:plan-reader). See \
             [`audit#F2`](hp-document:audit) and [`audit.md`](hp-document:audit)."
        );
        assert_eq!(
            linked("été : ``audit``"),
            "été : [``audit``](hp-document:audit)"
        );
    }

    #[test]
    fn other_words_and_code_stay_as_they_are() {
        for text in [
            "The audit is done.",
            "`cargo test`, `audits`, `src/audit.rs`",
            "```sh\n`audit`\n```\n",
            "[see `audit` here](https://example.com)",
            "a lone ` mark, audit",
            "",
        ] {
            assert_eq!(linked(text), text);
            assert!(matches!(link_documents(text, &NAMES), Cow::Borrowed(_)));
        }
        assert_eq!(link_documents("`audit`", &[]), "`audit`");
    }

    #[test]
    fn the_text_after_a_block_of_code_is_read_again() {
        let text = linked("```\n`audit`\n```\n`audit`");
        assert_eq!(text, "```\n`audit`\n```\n[`audit`](hp-document:audit)");
    }

    #[test]
    fn a_link_opens_a_document_the_task_has() {
        assert_eq!(linked_document("hp-document:audit", &NAMES), Some("audit"));
        assert_eq!(linked_document("hp-document:gone", &NAMES), None);
        assert_eq!(linked_document("documents/audit.md", &NAMES), Some("audit"));
        assert_eq!(linked_document("https://a.com/audit", &NAMES), None);
    }
}
