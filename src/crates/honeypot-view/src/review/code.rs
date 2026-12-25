//! The code of what is selected: the files a request changed, or a part of the rest.

use honeypot_core::review_guide::{RequestCode, RestFile, ReviewRequest};
use honeypot_core::{EditedFile, FileChange};
use honeypot_i18n::{tr, trf, trn};

use super::column::{by_hand, class_name, files_of};
use super::{FileKey, Review, Selected, files_count, request_name};
use crate::review_comments::file_name;

#[derive(Debug, Clone, PartialEq)]
pub struct CodeBlock {
    /// "Point 14", "Core", "All the code".
    pub title: String,
    /// "Code changed during this point": the title of the block on the phone.
    pub label: String,
    /// "2 files changed during this point, +18 −2". `None` for all the code: its diff counts.
    pub summary: Option<String>,
    /// "2 files".
    pub count: Option<String>,
    /// "See the 2 files". `None`: there is nothing to open.
    pub open: Option<String>,
    /// "Mixed changes: this code is that of points 12 and 14, done at the same time."
    pub mixed: Option<String>,
    /// What is lost, unsure, or changed by hand: one sentence each.
    pub notes: Vec<String>,
    pub repos: Vec<CodeRepo>,
    /// "This point" and "All the code": what the human can look at.
    pub scopes: [Scope; 2],
    pub reads: Reads,
}

/// The diff to ask for.
#[derive(Debug, Clone, PartialEq)]
pub enum Reads {
    /// `request_diff`, once for each.
    Requests(Vec<RequestCode>),
    /// The diff of the run, with these files only: `(repository, path)`.
    Files(Vec<(String, String)>),
    /// The diff of the run.
    Run,
    /// No diff: no code, or it is no longer kept.
    Nothing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope {
    pub label: String,
    /// The value for [`super::Writing::whole`].
    pub whole: bool,
    pub selected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeRepo {
    pub repo: String,
    /// Its name, when there are several.
    pub name: Option<String>,
    pub files: Vec<CodeFile>,
    /// "and 3 more files".
    pub more: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeFile {
    /// To give to [`super::Writing::see`] once it was opened.
    pub key: FileKey,
    pub path: String,
    /// "menu.tsx".
    pub name: String,
    /// Its path before, when it was renamed.
    pub from: Option<String>,
    pub change: FileChange,
    /// "+6 −2".
    pub lines: String,
    /// "changed by hand".
    pub by_hand: Option<String>,
    pub seen: bool,
}

/// `None`: nothing is selected.
pub fn code(review: &Review<'_>) -> Option<CodeBlock> {
    let selected = review.writing.selected?;
    let scopes = scopes(review, selected);
    if review.writing.whole {
        return Some(CodeBlock {
            title: tr("ui.guided.scope.all"),
            label: tr("ui.guided.scope.all"),
            summary: None,
            count: None,
            open: None,
            mixed: None,
            notes: Vec::new(),
            repos: Vec::new(),
            scopes,
            reads: Reads::Run,
        });
    }
    match selected {
        Selected::Request(point) => {
            let request = review.request(point)?;
            Some(of_request(review, request, scopes))
        }
        Selected::Code(class) => {
            let files = files_of(review.guide, class);
            Some(of_class(review, class_name(class), files, scopes))
        }
    }
}

fn scopes(review: &Review<'_>, selected: Selected) -> [Scope; 2] {
    let key = match selected {
        Selected::Code(_) => "ui.guided.scope.part",
        Selected::Request(_) if review.guide.again => "ui.guided.scope.moved",
        Selected::Request(_) => "ui.guided.scope.point",
    };
    let whole = review.writing.whole;
    [(key, false), ("ui.guided.scope.all", true)].map(|(key, of)| Scope {
        label: tr(key),
        whole: of,
        selected: whole == of,
    })
}

/// "+18 −2".
fn lines(files: &[&EditedFile]) -> String {
    let added: u64 = files.iter().map(|file| u64::from(file.added)).sum();
    let removed: u64 = files.iter().map(|file| u64::from(file.removed)).sum();
    format!("+{added} \u{2212}{removed}")
}

pub(super) fn rest_key(file: &RestFile) -> FileKey {
    // The rest has no snapshot to name: another count of lines is another version.
    FileKey {
        repo: file.repo.clone(),
        path: file.file.path.clone(),
        version: lines(&[&file.file]),
    }
}

fn file(review: &Review<'_>, key: FileKey, file: &EditedFile, by_hand: bool) -> CodeFile {
    let renamed = file.change == FileChange::Renamed;
    CodeFile {
        seen: review.writing.has_seen(&key),
        key,
        path: file.path.clone(),
        name: file_name(&file.path).to_owned(),
        from: file.from.clone().filter(|_| renamed),
        change: file.change,
        lines: lines(&[file]),
        by_hand: by_hand.then(|| tr("ui.guided.by_hand")),
    }
}

/// What to show of a request: only what moved, for one the human found good before.
fn shown(request: &ReviewRequest) -> (&[RequestCode], bool) {
    match &request.since_agreed {
        Some(moved) if !moved.is_empty() => (moved, true),
        _ => (&request.repos, false),
    }
}

fn of_request(review: &Review<'_>, request: &ReviewRequest, scopes: [Scope; 2]) -> CodeBlock {
    let (repos, since_agreed) = shown(request);
    let (label, changed) = if since_agreed {
        ("ui.guided.changed.agreed", "ui.guided.files.agreed")
    } else if review.guide.again && request.round > 1 {
        ("ui.guided.changed.review", "ui.guided.files.review")
    } else {
        ("ui.guided.changed.point", "ui.guided.files.point")
    };
    let (gone, kept): (Vec<_>, Vec<_>) = repos.iter().partition(|repo| repo.gone);
    let files: Vec<&EditedFile> = kept.iter().flat_map(|repo| &repo.files).collect();
    let more: u32 = kept.iter().map(|repo| repo.more_files).sum();
    let total = files.len() + more as usize;

    let several = repos.len() > 1;
    let mut notes = Vec::new();
    // Something may have moved, and nothing tells what: the whole request is to look at.
    if request.since_agreed.as_ref().is_some_and(Vec::is_empty) {
        notes.push(tr("ui.guided.maybe_moved"));
    }
    match (gone.as_slice(), several) {
        ([], _) => {}
        (_, false) => notes.push(tr("ui.guided.code_gone")),
        (gone, true) => {
            let names: Vec<String> = gone.iter().map(|repo| repo.repo.clone()).collect();
            let repos = ("repos", crate::thread::listed(&names));
            notes.push(trf("ui.guided.code_gone.in", &[repos]));
        }
    }
    if total == 0 && gone.is_empty() {
        notes.push(tr(match request.answer.is_some() {
            true => "ui.guided.no_code",
            false => "ui.guided.no_code_yet",
        }));
    }

    let of = |repo: &&RequestCode| CodeRepo {
        repo: repo.repo.clone(),
        name: several.then(|| repo.repo.clone()),
        files: (repo.files.iter())
            .map(|changed| {
                let key = FileKey {
                    repo: repo.repo.clone(),
                    path: changed.path.clone(),
                    version: repo.to.clone().unwrap_or_else(|| lines(&[changed])),
                };
                file(review, key, changed, false)
            })
            .collect(),
        more: (repo.more_files > 0).then(|| trn("ui.review.edits.more_files", repo.more_files)),
    };
    let known = total > 0;
    CodeBlock {
        title: request_name(request),
        label: tr(label),
        summary: known.then(|| {
            let changed = trn(changed, total);
            // Files are missing from the list: their lines are not counted.
            match more {
                0 => format!("{changed}, {}", lines(&files)),
                _ => changed,
            }
        }),
        count: known.then(|| files_count(total)),
        open: known.then(|| trn("ui.guided.see_files", total)),
        mixed: mixed(review, request),
        notes,
        repos: kept.iter().map(of).collect(),
        scopes,
        reads: match known {
            true => Reads::Requests(kept.into_iter().cloned().collect()),
            false => Reads::Nothing,
        },
    }
}

fn mixed(review: &Review<'_>, request: &ReviewRequest) -> Option<String> {
    if request.mixed_with.is_empty() {
        return None;
    }
    let mut ids = request.mixed_with.clone();
    ids.push(request.point);
    Some(trf("ui.guided.mixed", &[("numbers", review.listed(&ids))]))
}

fn of_class(review: &Review<'_>, title: String, all: &[RestFile], scopes: [Scope; 2]) -> CodeBlock {
    let mut repos: Vec<CodeRepo> = Vec::new();
    for one in all {
        let shown = file(review, rest_key(one), &one.file, one.by_hand);
        match repos.iter_mut().find(|repo| repo.repo == one.repo) {
            Some(repo) => repo.files.push(shown),
            None => repos.push(CodeRepo {
                repo: one.repo.clone(),
                name: None,
                files: vec![shown],
                more: None,
            }),
        }
    }
    if repos.len() > 1 {
        for repo in &mut repos {
            repo.name = Some(repo.repo.clone());
        }
    }
    let count = files_count(all.len());
    let edited: Vec<&EditedFile> = all.iter().map(|file| &file.file).collect();
    let path = |file: &RestFile| (file.repo.clone(), file.file.path.clone());
    CodeBlock {
        label: title.clone(),
        title,
        summary: Some(format!("{count}, {}", lines(&edited))),
        count: Some(count),
        open: Some(trn("ui.guided.see_files", all.len())),
        mixed: None,
        // Its lines say which one; no request explains it.
        notes: by_hand(all)
            .map(|files| trf("ui.guided.by_hand.note", &[("files", files)]))
            .into_iter()
            .collect(),
        repos,
        scopes,
        reads: Reads::Files(all.iter().map(path).collect()),
    }
}
