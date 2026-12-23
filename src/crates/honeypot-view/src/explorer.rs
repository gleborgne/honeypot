//! The files of a task as rows: one root per place (linked projects, then worktrees), then a
//! tree of folders. A search answers with a flat list instead.

use std::collections::{HashMap, HashSet};

use honeypot_client::{ChangedFile, FolderEntry, FoundFile, PlaceFileChange, PlaceKind, TaskPlace};
use honeypot_i18n::tr;

/// A folder or a file: the id of its place, and its path in it (`""`: the root).
pub type Spot = (String, String);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    Place(PlaceKind),
    Folder { open: bool },
    File,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRow {
    pub spot: Spot,
    pub kind: RowKind,
    pub name: String,
    pub depth: usize,
    /// How git says the file changed; for a folder, `Modified` when something changed in it.
    pub change: Option<PlaceFileChange>,
    /// Git ignores it.
    pub ignored: bool,
    /// A root: is it unfolded, and how many of its files changed.
    pub open: bool,
    pub changed: usize,
    /// In a search: where the file is.
    pub at: Option<String>,
}

/// "new", "modified"...
pub fn change_label(change: PlaceFileChange) -> String {
    tr(match change {
        PlaceFileChange::Added => "ui.thread.files.added",
        PlaceFileChange::Modified => "ui.thread.files.modified",
        PlaceFileChange::Deleted => "ui.thread.files.deleted",
        PlaceFileChange::Renamed => "ui.thread.files.renamed",
        PlaceFileChange::Conflicted => "ui.thread.files.conflicted",
    })
}

fn changes(place: &TaskPlace) -> &[ChangedFile] {
    place.git.as_ref().map_or(&[], |git| &git.files)
}

/// The folder, then the name.
pub fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

/// The roots, and what the unfolded folders hold. A folder not read yet shows nothing.
pub fn tree(
    places: &[TaskPlace],
    open: &HashSet<Spot>,
    folders: &HashMap<Spot, Vec<FolderEntry>>,
) -> Vec<FileRow> {
    let mut rows = Vec::new();
    for place in places {
        let spot = (place.id.clone(), String::new());
        let unfolded = open.contains(&spot);
        rows.push(FileRow {
            spot,
            kind: RowKind::Place(place.kind),
            name: place.name.clone(),
            depth: 0,
            change: None,
            ignored: false,
            open: unfolded,
            changed: changes(place).len(),
            at: None,
        });
        if unfolded {
            add_folder(place, "", 1, open, folders, &mut rows);
        }
    }
    rows
}

fn add_folder(
    place: &TaskPlace,
    folder: &str,
    depth: usize,
    open: &HashSet<Spot>,
    folders: &HashMap<Spot, Vec<FolderEntry>>,
    rows: &mut Vec<FileRow>,
) {
    let Some(entries) = folders.get(&(place.id.clone(), folder.to_owned())) else {
        return;
    };
    let mut entries = entries.clone();
    // A deleted file is not on the disk any more: git still tells about it.
    for file in changes(place) {
        let (parent, name) = split(&file.path);
        if file.change == PlaceFileChange::Deleted
            && parent == folder
            && entries.iter().all(|entry| entry.path != file.path)
        {
            entries.push(FolderEntry {
                name: name.to_owned(),
                path: file.path.clone(),
                is_dir: false,
                ignored: false,
            });
        }
    }
    entries.sort_by_cached_key(|entry| (!entry.is_dir, entry.name.to_lowercase()));
    for entry in entries {
        let spot = (place.id.clone(), entry.path.clone());
        let unfolded = entry.is_dir && open.contains(&spot);
        let change = if entry.is_dir {
            let inside = format!("{}/", entry.path);
            changes(place)
                .iter()
                .any(|file| file.path.starts_with(&inside))
                .then_some(PlaceFileChange::Modified)
        } else {
            changes(place)
                .iter()
                .find(|file| file.path == entry.path)
                .map(|file| file.change)
        };
        rows.push(FileRow {
            spot,
            kind: if entry.is_dir {
                RowKind::Folder { open: unfolded }
            } else {
                RowKind::File
            },
            name: entry.name,
            depth,
            change,
            ignored: entry.ignored,
            open: unfolded,
            changed: 0,
            at: None,
        });
        if unfolded {
            add_folder(place, &entry.path, depth + 1, open, folders, rows);
        }
    }
}

/// The answer of a search: the name of each file, and where it is.
pub fn found(places: &[TaskPlace], files: &[FoundFile]) -> Vec<FileRow> {
    files
        .iter()
        .filter_map(|file| {
            let place = places.iter().find(|place| place.id == file.place)?;
            let (folder, name) = split(&file.path);
            Some(FileRow {
                spot: (file.place.clone(), file.path.clone()),
                kind: RowKind::File,
                name: name.to_owned(),
                depth: 0,
                change: changes(place)
                    .iter()
                    .find(|changed| changed.path == file.path)
                    .map(|changed| changed.change),
                ignored: false,
                open: false,
                changed: 0,
                at: Some(if folder.is_empty() {
                    place.name.clone()
                } else {
                    format!("{} · {folder}", place.name)
                }),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_client::PlaceGit;

    fn place(id: &str, kind: PlaceKind, files: &[(&str, PlaceFileChange)]) -> TaskPlace {
        TaskPlace {
            id: id.into(),
            kind,
            name: format!("name-{id}"),
            project: None,
            path: "C:/p".into(),
            git: Some(PlaceGit {
                files: files
                    .iter()
                    .map(|(path, change)| ChangedFile {
                        path: (*path).into(),
                        change: *change,
                        added: 1,
                        removed: 0,
                    })
                    .collect(),
                ..PlaceGit::default()
            }),
        }
    }

    fn entry(path: &str, is_dir: bool) -> FolderEntry {
        FolderEntry {
            name: split(path).1.into(),
            path: path.into(),
            is_dir,
            ignored: false,
        }
    }

    fn spot(place: &str, path: &str) -> Spot {
        (place.into(), path.into())
    }

    #[test]
    fn roots_first_then_what_is_unfolded_with_deleted_files() {
        let places = [
            place("a", PlaceKind::Project, &[]),
            place(
                "b",
                PlaceKind::Worktree,
                &[
                    ("src/new.rs", PlaceFileChange::Added),
                    ("src/gone.rs", PlaceFileChange::Deleted),
                ],
            ),
        ];
        let folders = HashMap::from([
            (
                spot("b", ""),
                vec![entry("src", true), entry("README.md", false)],
            ),
            (spot("b", "src"), vec![entry("src/new.rs", false)]),
        ]);
        let open = HashSet::from([spot("b", ""), spot("b", "src")]);
        let rows = tree(&places, &open, &folders);
        let seen: Vec<_> = rows
            .iter()
            .map(|row| (row.name.as_str(), row.depth, row.change))
            .collect();
        assert_eq!(
            seen,
            [
                ("name-a", 0, None),
                ("name-b", 0, None),
                ("src", 1, Some(PlaceFileChange::Modified)),
                ("gone.rs", 2, Some(PlaceFileChange::Deleted)),
                ("new.rs", 2, Some(PlaceFileChange::Added)),
                ("README.md", 1, None),
            ]
        );
        assert_eq!((rows[0].changed, rows[1].changed), (0, 2));
    }

    #[test]
    fn a_search_says_where_each_file_is() {
        let places = [place("a", PlaceKind::Project, &[])];
        let file = |place: &str, path: &str| FoundFile {
            place: place.into(),
            path: path.into(),
        };
        let rows = found(
            &places,
            &[
                file("a", "src/app/menu.ts"),
                file("a", "menu.md"),
                file("gone", "menu.rs"),
            ],
        );
        let seen: Vec<_> = rows
            .iter()
            .map(|row| (row.name.as_str(), row.at.as_deref().unwrap()))
            .collect();
        assert_eq!(
            seen,
            [("menu.ts", "name-a · src/app"), ("menu.md", "name-a")]
        );
    }
}
