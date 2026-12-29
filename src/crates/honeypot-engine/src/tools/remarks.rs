//! The remarks of a verdict (spec §8, "A review by an agent"): read here and not with the rest
//! of the call, so that a wrong one is told to the agent, and counted.

use honeypot_core::agent_review::{MAX_REMARKS, Remark, RemarkPlace, RemarkSeverity};
use honeypot_core::event::PlaceLines;
use serde::Deserialize;

use super::ToolError;

/// Longest title made out of a text.
const TITLE_CHARS: usize = 120;
/// The most a remark says: it may become a point of the human.
const TEXT_CHARS: usize = 4_000;

#[derive(Deserialize)]
struct Written {
    severity: RemarkSeverity,
    #[serde(default)]
    title: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    place: Option<WrittenPlace>,
    #[serde(default)]
    criterion: Option<u32>,
    #[serde(default)]
    point: Option<u64>,
}

#[derive(Deserialize)]
struct WrittenPlace {
    #[serde(default)]
    repo: Option<String>,
    path: String,
    #[serde(default)]
    lines: Option<WrittenLines>,
}

/// Agents write `31`, `"31"`, `"31-40"` or `{start, end}`.
#[derive(Deserialize)]
#[serde(untagged)]
enum WrittenLines {
    One(u32),
    Range { start: u32, end: u32 },
    Text(String),
}

impl WrittenLines {
    fn read(self) -> Result<Option<PlaceLines>, String> {
        let (start, end) = match self {
            Self::One(line) => (line, line),
            Self::Range { start, end } => (start, end),
            Self::Text(text) => {
                let text = text.trim();
                if text.is_empty() {
                    return Ok(None);
                }
                let (start, end) = text.split_once('-').unwrap_or((text, text));
                let line = |part: &str| {
                    let digits = part.trim().trim_start_matches(['L', 'l']);
                    digits.parse::<u32>()
                };
                match (line(start), line(end)) {
                    (Ok(start), Ok(end)) => (start, end),
                    _ => return Err(format!("`lines` is `31` or `31-40`, not {text:?}")),
                }
            }
        };
        if start == 0 || end < start {
            return Err(format!("no lines {start}-{end}: they go from 1"));
        }
        Ok(Some(PlaceLines { start, end }))
    }
}

/// A path of a repository, written with `/`.
fn path_of(written: &str) -> Result<String, String> {
    let path = written.trim().replace('\\', "/");
    let path = path.trim_start_matches("./");
    let outside =
        path.starts_with('/') || path.contains(':') || path.split('/').any(|part| part == "..");
    if path.is_empty() || outside {
        return Err(format!(
            "`path` is relative to the repository, not {written:?}"
        ));
    }
    Ok(path.to_owned())
}

fn some_text(text: Option<String>) -> Option<String> {
    text.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty())
}

fn cut(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((at, _)) => format!("{}…", text[..at].trim_end()),
        None => text.to_owned(),
    }
}

fn read_one(written: serde_json::Value, criteria: usize) -> Result<Remark, String> {
    let written: Written = serde_json::from_value(written).map_err(|e| e.to_string())?;
    let mut title = written.title.trim().to_owned();
    let mut text = written.text.trim().to_owned();
    if title.is_empty() {
        let (first, rest) = text.split_once('\n').unwrap_or((&text, ""));
        let short = first.chars().count() <= TITLE_CHARS;
        let start = cut(first.trim(), TITLE_CHARS);
        // A first line too long is the text, and its beginning the title.
        let rest = if short { rest.trim() } else { &text }.to_owned();
        (title, text) = (start, rest);
    }
    if title.is_empty() {
        return Err("it says nothing: give a `title` and a `text`".to_owned());
    }
    let place = match written.place {
        None => None,
        Some(place) => Some(RemarkPlace {
            repo: some_text(place.repo),
            path: path_of(&place.path)?,
            lines: place.lines.map_or(Ok(None), WrittenLines::read)?,
        }),
    };
    if let Some(id) = written.criterion
        && !(1..=criteria).contains(&(id as usize))
    {
        return Err(match criteria {
            0 => "this task has no success criterion".to_owned(),
            last => format!("no success criterion {id}: they go from 1 to {last}"),
        });
    }
    Ok(Remark {
        id: 0,
        severity: written.severity,
        title: cut(&title, TITLE_CHARS),
        text: cut(&text, TEXT_CHARS),
        place,
        criterion: written.criterion,
        point: written.point,
        by: None,
    })
}

/// The remarks, the gravest first, numbered from 1.
pub(super) fn read(
    written: Vec<serde_json::Value>,
    criteria: usize,
) -> Result<Vec<Remark>, ToolError> {
    if written.len() > MAX_REMARKS {
        return Err(ToolError::invalid(format!(
            "{} remarks: {MAX_REMARKS} at most, keep those that matter",
            written.len()
        )));
    }
    let mut remarks = Vec::with_capacity(written.len());
    for (i, one) in written.into_iter().enumerate() {
        let read = read_one(one, criteria);
        remarks.push(read.map_err(|e| ToolError::invalid(format!("remark {}: {e}", i + 1)))?);
    }
    remarks.sort_by_key(|r| r.severity);
    for (id, remark) in (1..).zip(&mut remarks) {
        remark.id = id;
    }
    Ok(remarks)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn remarks_are_sorted_and_numbered() {
        let remarks = read(
            vec![
                json!({"severity": "light", "text": "No result stays in English.\nSee the menu."}),
                json!({"severity": "grave", "title": "Accents", "text": "Helene.",
                    "place": {"path": ".\\src\\search.ts", "lines": "31-40"}, "criterion": 1}),
                json!({"severity": "medium", "title": "Blink",
                    "place": {"path": "src/a.ts", "lines": 88, "repo": " "}, "point": 4}),
            ],
            1,
        )
        .unwrap();
        let ids: Vec<_> = remarks.iter().map(|r| (r.id, r.title.as_str())).collect();
        assert_eq!(
            ids,
            [
                (1, "Accents"),
                (2, "Blink"),
                (3, "No result stays in English.")
            ]
        );
        assert_eq!(remarks[2].text, "See the menu.");
        assert!(remarks[2].is_unplaced());
        let place = remarks[0].place.as_ref().unwrap();
        assert_eq!(place.path, "src/search.ts");
        assert_eq!(place.lines, Some(PlaceLines { start: 31, end: 40 }));
        let place = remarks[1].place.as_ref().unwrap();
        assert_eq!((&place.repo, place.lines.unwrap().end), (&None, 88));
    }

    #[test]
    fn a_wrong_remark_is_refused_with_its_number() {
        let fine = json!({"severity": "light", "title": "T"});
        for (wrong, why) in [
            (json!({"severity": "blocker", "title": "T"}), "blocker"),
            (json!({"severity": "light"}), "says nothing"),
            (
                json!({"severity": "light", "title": "T", "criterion": 3}),
                "from 1 to 2",
            ),
            (
                json!({"severity": "light", "title": "T", "place": {"path": "../x"}}),
                "relative",
            ),
            (
                json!({"severity": "light", "title": "T", "place": {"path": "C:/x"}}),
                "relative",
            ),
            (
                json!({"severity": "light", "title": "T", "place": {"path": "x", "lines": "9-2"}}),
                "from 1",
            ),
        ] {
            let e = read(vec![fine.clone(), wrong], 2).unwrap_err();
            assert!(e.message.starts_with("remark 2: "), "{}", e.message);
            assert!(e.message.contains(why), "{}", e.message);
        }
        let many = vec![fine; MAX_REMARKS + 1];
        assert!(read(many, 0).unwrap_err().message.contains("30 at most"));
    }
}
