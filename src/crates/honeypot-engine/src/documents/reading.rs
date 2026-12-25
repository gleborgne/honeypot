//! Reading the Markdown of a document: its headings, the part an agent asks for, and what an
//! artifact nobody described is about.

use std::collections::BTreeMap;

use honeypot_core::DocumentKind;

use super::{DocumentExcerpt, ItemBrief, MAX_SUMMARY_CHARS, QuestionBrief, StoredDocument};
use crate::tools::ToolError;

/// Longest text `read_document` returns at once.
const MAX_READ_CHARS: usize = 30_000;

/// The code fence a line starts with: its character, its length and what follows it.
fn fence(line: &str) -> Option<(char, usize, &str)> {
    let line = line.trim();
    let mark = line.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let rest = line.trim_start_matches(mark);
    let length = line.len() - rest.len();
    (length >= 3).then(|| (mark, length, rest.trim()))
}

/// Headings outside code blocks: (byte offset, level, title). A block that nobody closes hides
/// nothing: neither the end of the text nor the next block that opens.
fn headings(text: &str) -> Vec<(usize, usize, &str)> {
    let mut out = Vec::new();
    // The open block, and the headings that are lines of code once it closes.
    let mut open: Option<(char, usize)> = None;
    let mut inside = Vec::new();
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        if let Some((mark, length, info)) = fence(line) {
            match open {
                None => open = Some((mark, length)),
                Some((m, l)) if m == mark && length >= l => {
                    if info.is_empty() {
                        open = None;
                        inside.clear();
                    } else {
                        // Only an opening says a language: the one before never closed.
                        open = Some((mark, length));
                        out.append(&mut inside);
                    }
                }
                Some(_) => {}
            }
        } else {
            let level = line.bytes().take_while(|b| *b == b'#').count();
            if (1..=6).contains(&level) && line[level..].starts_with([' ', '\t']) {
                let title = line[level..].trim().trim_end_matches('#').trim_end();
                let found = (offset, level, title);
                if open.is_some() {
                    inside.push(found);
                } else {
                    out.push(found);
                }
            }
        }
        offset += line.len();
    }
    out.append(&mut inside);
    out
}

/// The section whose title matches, with its sub-sections.
fn section(text: &str, matches: impl Fn(&str) -> bool) -> Option<&str> {
    let all = headings(text);
    let ix = all.iter().position(|(_, _, title)| matches(title))?;
    let (start, level, _) = all[ix];
    let end = all[ix + 1..]
        .iter()
        .find(|(_, l, _)| *l <= level)
        .map_or(text.len(), |(offset, _, _)| *offset);
    Some(text[start..end].trim_end())
}

/// The section about an item: its heading starts with the id (`### F1 — Slow query`). A heading
/// that only names it (`## After F1`) is about something else.
pub fn item_section<'a>(text: &'a str, item: &str) -> Option<&'a str> {
    section(text, |title| starts_with_id(title, item))
}

fn starts_with_id(title: &str, id: &str) -> bool {
    let title = title.trim_start_matches(|c: char| !c.is_alphanumeric());
    let Some((start, rest)) = title.split_at_checked(id.len()) else {
        return false;
    };
    // `12.` ends the id, `12.5` is another one.
    let after = rest.strip_prefix('.').unwrap_or(rest).chars().next();
    let ends = after.is_none_or(|c| !(c.is_alphanumeric() || matches!(c, '-' | '_' | '.')));
    !id.is_empty() && start.eq_ignore_ascii_case(id) && ends
}

fn named_section<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let name = name.trim().trim_start_matches('#').trim();
    section(text, |title| title.eq_ignore_ascii_case(name)).or_else(|| {
        let name = name.to_lowercase();
        section(text, |title| title.to_lowercase().contains(&name))
    })
}

fn head(text: &str, chars: usize) -> &str {
    text.char_indices()
        .nth(chars)
        .map_or(text, |(end, _)| &text[..end])
}

/// The item a section is asked by: `12`, or `# 12`.
fn item_text<'a>(texts: &'a BTreeMap<String, String>, part: &str) -> Option<&'a str> {
    let id = part.trim().trim_start_matches('#').trim();
    texts.get(id).map(String::as_str)
}

/// The part of a document an agent asked for.
pub fn excerpt(
    name: String,
    document: &StoredDocument,
    part: Option<&str>,
    item: Option<&str>,
) -> Result<DocumentExcerpt, ToolError> {
    let StoredDocument {
        record,
        text,
        item_texts,
    } = document;
    let titles = || -> Vec<String> {
        headings(text)
            .into_iter()
            .map(|(_, level, title)| format!("{} {title}", "#".repeat(level)))
            .collect()
    };
    let mut out = DocumentExcerpt {
        name,
        title: record.title.clone(),
        version: record.version,
        text: String::new(),
        headings: Vec::new(),
        items: Vec::new(),
        questions: Vec::new(),
    };
    let body = if let Some(id) = item {
        let found = record
            .items
            .iter()
            .find(|i| i.id.eq_ignore_ascii_case(id.trim()))
            .ok_or_else(|| {
                let ids: Vec<&str> = record.items.iter().map(|i| i.id.as_str()).collect();
                ToolError::not_found(format!("item {id:?}; its items: {}", ids.join(", ")))
            })?;
        out.items.push(ItemBrief::new(found, true));
        match item_texts {
            Some(texts) => texts.get(&found.id).map_or("", String::as_str),
            None => item_section(text, &found.id).unwrap_or_default(),
        }
    } else if let Some(text) = part.and_then(|part| item_text(item_texts.as_ref()?, part)) {
        text
    } else if let Some(part) = part {
        named_section(text, part).ok_or_else(|| {
            ToolError::not_found(format!(
                "section {part:?}; its headings:\n{}",
                titles().join("\n")
            ))
        })?
    } else {
        out.items = record
            .items
            .iter()
            .map(|i| ItemBrief::new(i, false))
            .collect();
        out.questions = record.questions.iter().map(QuestionBrief::new).collect();
        text
    };
    let kept = head(body, MAX_READ_CHARS);
    out.text = kept.to_owned();
    if kept.len() < body.len() {
        out.headings = titles();
        out.text.push_str(
            "\n\n[Cut here: too long. Read the rest with `section`, using a heading of the list.]",
        );
    }
    Ok(out)
}

/// Title, summary and kind of a Markdown artifact nobody described.
pub fn describe(name: &str, text: &str) -> (String, String, DocumentKind) {
    let title = headings(text)
        .first()
        .map(|(_, _, title)| (*title).to_owned())
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| name.trim_end_matches(".md").to_owned());
    let paragraph: Vec<&str> = text
        .lines()
        .map(str::trim)
        .skip_while(|l| l.is_empty() || l.starts_with(['#', '-', '*', '|', '>', '`', '<']))
        .take_while(|l| !l.is_empty())
        .collect();
    let paragraph = paragraph.join(" ");
    let mut summary = head(&paragraph, MAX_SUMMARY_CHARS).to_owned();
    if summary.len() < paragraph.len() {
        summary.push('…');
    }
    let lower = name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| lower.contains(w));
    let kind = if has(&["plan"]) {
        DocumentKind::Plan
    } else if has(&["audit", "review", "findings"]) {
        DocumentKind::Audit
    } else if has(&["report", "summary", "result"]) {
        DocumentKind::Report
    } else {
        DocumentKind::Other
    };
    (title, summary, kind)
}

/// Words of the names of technical outputs, which are no reading for the human.
const TECHNICAL: [&str; 7] = [
    "verdict", "log", "logs", "diff", "patch", "status", "checks",
];

/// The text of an artifact that is a document: Markdown, or prose without extension. Otherwise
/// why it is not one.
pub(super) fn document_text<'a>(name: &str, content: &'a [u8]) -> Result<&'a str, &'static str> {
    const NOT_PROSE: &str = "only Markdown (`.md`) and prose are";
    let text = std::str::from_utf8(content).map_err(|_| NOT_PROSE)?;
    if name.ends_with(".md") {
        return Ok(text);
    }
    let file = name.rsplit('/').next().unwrap_or(name).to_ascii_lowercase();
    let technical = file.contains('.') || file.split(['-', '_']).any(|w| TECHNICAL.contains(&w));
    let body = text.trim();
    let prose = body.contains(char::is_whitespace)
        && !body.starts_with("diff --git")
        && serde_json::from_str::<serde_json::Value>(body).is_err();
    if technical || !prose {
        return Err(NOT_PROSE);
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AUDIT: &str = "# Audit of the API\n\nTwo problems\nwere found.\n\n## Findings\n\n\
                         ### F1 — Slow query\n\nAn index is missing.\n\n```sh\n# not a heading\n```\n\n\
                         ### F10: Big images\n\nCompress them.\n\n## Method\n\nReading.\n";

    #[test]
    fn sections_stop_at_the_next_heading_of_their_level() {
        let f1 = item_section(AUDIT, "f1").unwrap();
        assert!(f1.starts_with("### F1"), "{f1}");
        assert!(
            f1.contains("# not a heading") && !f1.contains("F10"),
            "{f1}"
        );
        assert!(item_section(AUDIT, "F2").is_none());
        let findings = named_section(AUDIT, "## Findings").unwrap();
        assert!(findings.contains("F10") && !findings.contains("Method"));
        assert!(named_section(AUDIT, "meth").unwrap().contains("Reading."));
    }

    #[test]
    fn artifacts_describe_themselves() {
        let (title, summary, kind) = describe("audit.md", AUDIT);
        assert_eq!(title, "Audit of the API");
        assert_eq!(summary, "Two problems were found.");
        assert_eq!(kind, DocumentKind::Audit);
        let (title, summary, kind) = describe("plan.md", "1. Print hello");
        assert_eq!((title.as_str(), kind), ("plan", DocumentKind::Plan));
        assert_eq!(summary, "1. Print hello");
    }

    #[test]
    fn an_item_is_found_by_the_start_of_its_heading() {
        let plan =
            "# Plan\n\n## \u{c9}tape 12\n\nNo.\n\n## 12.5 Other\n\n## **12.** Menu\n\nYes.\n";
        let found = item_section(plan, "12").unwrap();
        assert!(found.ends_with("Yes."), "{found}");
        assert!(item_section("## After F1\n\nx\n", "F1").is_none());
        assert!(item_section("## F1-bis\n\nx\n", "F1").is_none());
        assert!(item_section("## \u{c9}\n", "F").is_none());
    }

    #[test]
    fn a_fence_nobody_closes_hides_no_heading() {
        let titles = |text| -> Vec<&str> { headings(text).iter().map(|h| h.2).collect() };
        assert_eq!(titles("# A\n\n```\nopen\n\n# B\n"), ["A", "B"]);
        let twice = "# A\n```\nopen\n# B\n```sh\n# code\n```\n# C\n";
        assert_eq!(titles(twice), ["A", "B", "C"]);
        // A longer fence, or another kind, holds the shorter one.
        let nested = "# A\n````md\n```sh\n# code\n```\n# code\n````\n~~~\n```\n# code\n~~~\n# B\n";
        assert_eq!(titles(nested), ["A", "B"]);
    }

    #[test]
    fn only_markdown_and_prose_are_documents() {
        for (name, text) in [
            ("plan.md", "1"),
            ("summary", "All is well."),
            ("review/findings", "No finding."),
        ] {
            assert!(document_text(name, text.as_bytes()).is_ok(), "{name}");
        }
        for (name, text) in [
            ("verdict", "It is good."),
            ("review/verdict", "It is good."),
            ("test-log", "It is good."),
            ("notes.txt", "It is good."),
            ("data", "[1, 2]"),
            ("changes", "diff --git a/x b/x"),
            ("commit", "a1b2c3"),
            ("empty", " \n"),
        ] {
            assert!(document_text(name, text.as_bytes()).is_err(), "{name}");
        }
        assert!(document_text("picture", &[0xff, 0xfe]).is_err());
    }
}
