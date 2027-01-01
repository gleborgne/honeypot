//! Reading the Markdown of a document: its headings, the part an agent asks for, and what an
//! artifact nobody described is about.

use std::collections::BTreeMap;

use honeypot_core::DocumentKind;

use super::{DocumentExcerpt, ItemBrief, MAX_SUMMARY_CHARS, QuestionBrief, StoredDocument};
use crate::tools::ToolError;

/// Longest text `read_document` returns at once.
const MAX_READ_CHARS: usize = 30_000;

pub use honeypot_core::sections::item_section;
use honeypot_core::sections::{headings, named_section};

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
        tries: Vec::new(),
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
        out.tries.clone_from(&record.tries);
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
    let summary = conclusion(text);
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

/// The part where an author puts the result, in the two languages of the app.
const IN_SHORT: [&str; 7] = [
    "en bref",
    "in short",
    "résultat",
    "le résultat",
    "result",
    "tl;dr",
    "l'essentiel",
];

/// What a text says first: its part "In short", else its beginning.
fn conclusion(text: &str) -> String {
    let in_short = headings(text).into_iter().find_map(|(at, _, title)| {
        let title = title.trim_matches(['*', ':', ' ']).to_lowercase();
        let body = text[at..].split_once('\n')?.1;
        IN_SHORT.contains(&title.as_str()).then_some(body)
    });
    let said = in_short.map(first_words).filter(|said| !said.is_empty());
    said.unwrap_or_else(|| first_words(text))
}

/// The first paragraph, or the first list, whichever comes first: as sentences, the whole ones
/// that fit. Headings, pictures, tables and code say nothing alone.
fn first_words(text: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut fenced = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with("```") || line.starts_with("~~~") {
            if !parts.is_empty() {
                break;
            }
            fenced = !fenced;
            continue;
        }
        let silent = line.starts_with(['#', '|', '>', '<']) || line.starts_with("![");
        if fenced || line.is_empty() || silent {
            // A list goes on over its empty lines, a paragraph does not.
            if parts.is_empty() {
                continue;
            }
            break;
        }
        match ["- ", "* ", "+ "].iter().find_map(|m| line.strip_prefix(m)) {
            Some(item) => parts.push(item.trim().to_owned()),
            None => match parts.last_mut() {
                Some(part) => {
                    part.push(' ');
                    part.push_str(line);
                }
                None => parts.push(line.to_owned()),
            },
        }
    }
    let listed = parts.len() > 1;
    let mut out = String::new();
    for mut part in parts {
        if listed && !part.ends_with(['.', '!', '?', ':', '…']) {
            part.push('.');
        }
        if !out.is_empty() {
            if out.len() + part.len() + 1 > MAX_SUMMARY_CHARS {
                break;
            }
            out.push(' ');
        }
        out.push_str(&part);
    }
    let kept = head(&out, MAX_SUMMARY_CHARS);
    match kept.len() < out.len() {
        true => format!("{kept}…"),
        false => out,
    }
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
    fn a_summary_says_the_result_even_in_a_list() {
        let summary = |text| describe("summary.md", text).1;
        // The result first, then a detail: the list wins over the paragraph after it.
        let list = "# Résumé\n\n- **PC** : les menus glissent\n- **Téléphone** : l'appui se voit.\n\n\
                    Le détail est dans le rapport.\n";
        assert_eq!(
            summary(list),
            "**PC** : les menus glissent. **Téléphone** : l'appui se voit."
        );
        let short = "# Fenêtres\n\nUn mot avant.\n\n## En bref\n\n- Elles restent ouvertes.\n\n\
                     ## La cause\n\nUne réponse en retard.\n";
        assert_eq!(summary(short), "Elles restent ouvertes.");
        assert_eq!(
            summary("# A\n\n- tout est fait\n  et testé\n"),
            "tout est fait et testé"
        );
        assert_eq!(
            summary("# A\n\n```\ncode\n```\n\n![x](a.png)\n\nVu.\n"),
            "Vu."
        );
        // Whole sentences only, as many as fit.
        let long = format!("- {}\n- {}\n", "a".repeat(200), "b".repeat(200));
        assert_eq!(summary(&long).len(), 201);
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
