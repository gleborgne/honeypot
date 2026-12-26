//! Where a point was written, in words, and what a click on it opens.

use honeypot_client::TaskPlace;
use honeypot_client::board::BoardTask;
use honeypot_core::{NoteLines, NoteSide, PlaceLines, PointPlace, Relocated};
use honeypot_i18n::{tr, trf};

use crate::review_comments::{file_name, line_text, place_text};
use crate::review_places::Anchor;
use crate::style::AppIcon;

/// What a click on the place opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaceTarget {
    Code {
        repo: Option<String>,
        path: String,
        /// The version it was written on.
        revision: Option<String>,
        side: NoteSide,
        /// `None`: its words are gone, only the file can be opened.
        line: Option<u32>,
    },
    /// The entry of the thread.
    Message { entry: String },
    Document {
        name: String,
        version: u32,
        section: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceWords {
    pub icon: AppIcon,
    /// "menu.tsx, line 48", "menu.tsx, line 61 (line 52 at first)", "menu.tsx, moved".
    pub text: String,
    /// `None`: nothing to open (a terminal keeps no text).
    pub opens: Option<PlaceTarget>,
    /// "Open menu.tsx at line 48".
    pub hint: Option<String>,
    /// What was selected, to quote under the point.
    pub excerpt: Option<String>,
    /// The words are no longer where they were: show the excerpt, under [`at_first`].
    pub lost: bool,
}

/// The folders where a file of this repository is: two repositories of a task can hold the same path.
/// All of them when the place names no repository, or one that no folder can be told from.
pub fn folders_of<'a>(places: &'a [TaskPlace], repo: Option<&str>) -> Vec<&'a TaskPlace> {
    let is_of = |place: &TaskPlace, repo: &str| {
        let folder = place.path.trim_end_matches(['/', '\\']);
        let folder = folder.rsplit(['/', '\\']).next();
        let named = place.name.rsplit_once(" / ");
        folder == Some(repo) || named.is_some_and(|(_, name)| name == repo)
    };
    let of: Vec<&TaskPlace> = repo.map_or_else(Vec::new, |repo| {
        places.iter().filter(|place| is_of(place, repo)).collect()
    });
    if of.is_empty() {
        return places.iter().collect();
    }
    of
}

/// Above the excerpt of a place that is lost: "At first".
pub fn at_first() -> String {
    tr("ui.points.place.was")
}

/// `now`: where [`honeypot_core::relocate`] finds it in the text of today; `None` when nobody
/// looked.
pub fn place_words(task: &BoardTask, place: &PointPlace, now: Option<Relocated>) -> PlaceWords {
    let lost = now == Some(Relocated::Lost);
    let excerpt = Some(place.excerpt().trim().to_owned()).filter(|text| !text.is_empty());
    let (icon, text, opens, hint) = match place {
        PointPlace::Code {
            repo,
            path,
            revision,
            side,
            lines,
            ..
        } => {
            let name = file_name(path).to_owned();
            let line = match now {
                Some(Relocated::Lost) => None,
                Some(Relocated::Same(at) | Relocated::Moved(at)) => Some(at.start),
                None => Some(lines.start),
            };
            let hint = match line {
                Some(line) => {
                    let args = [("name", name), ("line", line.to_string())];
                    trf("ui.points.place.open.code", &args)
                }
                None => trf("ui.points.place.open.file", &[("name", name)]),
            };
            let opens = PlaceTarget::Code {
                repo: repo.clone(),
                path: path.clone(),
                revision: revision.clone(),
                side: *side,
                line,
            };
            let text = code_text(path, *side, *lines, now);
            (AppIcon::CodePlace, text, Some(opens), Some(hint))
        }
        PointPlace::Message { entry, .. } => (
            AppIcon::Chat,
            tr("ui.points.place.message"),
            Some(PlaceTarget::Message {
                entry: entry.clone(),
            }),
            Some(tr("ui.points.place.open.message")),
        ),
        PointPlace::Document {
            name,
            version,
            section,
            ..
        } => (
            AppIcon::FileRead,
            moved_away(document_text(task, name, section.as_deref()), lost),
            Some(PlaceTarget::Document {
                name: name.clone(),
                version: *version,
                section: section.clone(),
            }),
            Some(tr("ui.points.place.open.document")),
        ),
        PointPlace::Terminal { .. } => (
            AppIcon::Terminal,
            tr("ui.points.place.terminal"),
            None,
            None,
        ),
    };
    PlaceWords {
        icon,
        text,
        opens,
        hint,
        excerpt,
        lost: lost && matches!(place, PointPlace::Code { .. } | PointPlace::Document { .. }),
    }
}

fn code_text(path: &str, side: NoteSide, lines: PlaceLines, now: Option<Relocated>) -> String {
    let at = |lines: PlaceLines| NoteLines {
        side,
        start: lines.start,
        end: lines.end,
    };
    let place = |lines: PlaceLines| {
        place_text(&Anchor {
            path: path.to_owned(),
            lines: Some(at(lines)),
        })
    };
    match now {
        Some(Relocated::Moved(today)) => {
            let args = [("place", place(today)), ("before", line_text(at(lines)))];
            trf("ui.points.place.moved", &args)
        }
        Some(Relocated::Lost) => moved_away(file_name(path).to_owned(), true),
        Some(Relocated::Same(_)) | None => place(lines),
    }
}

fn moved_away(place: String, lost: bool) -> String {
    match lost {
        true => trf("ui.points.place.lost", &[("place", place)]),
        false => place,
    }
}

/// "Audit, “Images”": the title of the document, its name when the task no longer lists it.
fn document_text(task: &BoardTask, name: &str, section: Option<&str>) -> String {
    let known = task.document_names.iter().find(|d| d.name == name);
    let title = known.map(|d| d.title.trim()).filter(|t| !t.is_empty());
    let title = title.unwrap_or(name).to_owned();
    match super::words::worded(section) {
        Some(section) => trf(
            "ui.points.place.section",
            &[("name", title), ("section", section.to_owned())],
        ),
        None => title,
    }
}
