//! The themes the human imported: a folder with one file each (`theme_file.rs`).

use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

use honeypot_config::writer::slugify;

use crate::theme::Theme;
use crate::theme_file::{self, Problem, ThemeFile, ThemeFileError};

/// Of a file to import, in bytes. A whole theme takes 3 000.
const LARGEST: u64 = 256 * 1024;

#[derive(Debug, Clone)]
pub struct ThemeLibrary {
    folder: PathBuf,
}

/// A file of the library.
#[derive(Debug, Clone, PartialEq)]
pub struct Saved {
    /// Its file, without the extension.
    pub id: String,
    /// The error: a file broken since its import.
    pub file: Result<ThemeFile, ThemeFileError>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Imported {
    pub id: String,
    pub name: String,
    /// It took the place of the theme with the same name.
    pub replaced: bool,
}

#[derive(Debug)]
pub enum ImportError {
    /// The file is not a theme.
    Theme(ThemeFileError),
    Io(io::Error),
}

impl From<io::Error> for ImportError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

impl ThemeLibrary {
    /// The folder is made at the first import.
    pub fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    fn path(&self, id: &str) -> PathBuf {
        self.folder.join(format!("{id}.yaml"))
    }

    /// The themes by name, the broken files last.
    pub fn list(&self) -> Vec<Saved> {
        let files = std::fs::read_dir(&self.folder).into_iter().flatten();
        let mut found: Vec<Saved> = files
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|e| e == "yaml"))
            .filter_map(|path| {
                let id = path.file_stem()?.to_str()?.to_owned();
                let file = theme_file::read(&read_text(&path).ok()?);
                Some(Saved { id, file })
            })
            .collect();
        found.sort_by_cached_key(|saved| match &saved.file {
            Ok(file) => (false, file.name.to_lowercase()),
            Err(_) => (true, saved.id.clone()),
        });
        found
    }

    /// `None`: it is gone or broken.
    pub fn theme(&self, id: &str) -> Option<Theme> {
        let mut themes = self.list().into_iter();
        let saved = themes.find(|saved| saved.id == id)?;
        saved.file.ok().map(|file| file.theme)
    }

    /// Copies the file `from` here. A theme of the same name is replaced: it is how a human
    /// changes one.
    pub fn import(&self, from: &Path) -> Result<Imported, ImportError> {
        let text = read_text(from).map_err(|e| match e.kind() {
            // A picture, a program: not even text.
            io::ErrorKind::InvalidData => ImportError::Theme(ThemeFileError {
                line: None,
                problem: Problem::Unreadable,
            }),
            _ => ImportError::Io(e),
        })?;
        let name = theme_file::read(&text).map_err(ImportError::Theme)?.name;
        let known = self.list().into_iter();
        let same = known
            .filter(|saved| saved.file.as_ref().is_ok_and(|file| file.name == name))
            .map(|saved| saved.id)
            .next();
        let replaced = same.is_some();
        let id = same.unwrap_or_else(|| self.free_id(&name));
        std::fs::create_dir_all(&self.folder)?;
        std::fs::write(self.path(&id), text)?;
        Ok(Imported { id, name, replaced })
    }

    fn free_id(&self, name: &str) -> String {
        let id = file_id(name);
        if !self.path(&id).exists() {
            return id;
        }
        (2..)
            .map(|n| format!("{id}-{n}"))
            .find(|id| !self.path(id).exists())
            .unwrap_or(id)
    }

    pub fn delete(&self, id: &str) -> io::Result<()> {
        std::fs::remove_file(self.path(id))
    }
}

fn read_text(path: &Path) -> io::Result<String> {
    let mut text = String::new();
    let file = std::fs::File::open(path)?;
    // One byte more than allowed: a file that reaches it is too large.
    file.take(LARGEST + 1).read_to_string(&mut text)?;
    if text.len() as u64 > LARGEST {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    Ok(text)
}

/// `Forêt d'été` gives `theme-foret-d-ete`: a name every system accepts.
fn file_id(name: &str) -> String {
    match slugify(name).as_str() {
        "" => "theme".into(),
        slug => format!("theme-{slug}"),
    }
}

/// The name offered for the file of an exported theme.
pub fn export_name(name: &str) -> String {
    format!("{}.yaml", file_id(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(name: &str, base: &str) -> String {
        format!("version: 1\nname: {name}\nbase: {base}\n")
    }

    struct Place {
        dir: tempfile::TempDir,
        library: ThemeLibrary,
    }

    impl Place {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let library = ThemeLibrary::new(dir.path().join("data").join("themes"));
            Self { dir, library }
        }

        fn import(&self, text: &str) -> Result<Imported, ImportError> {
            let from = self.dir.path().join("given.yaml");
            std::fs::write(&from, text).unwrap();
            self.library.import(&from)
        }

        fn names(&self) -> Vec<String> {
            let themes = self.library.list().into_iter();
            themes
                .map(|s| s.file.map_or(s.id, |file| file.name))
                .collect()
        }
    }

    #[test]
    fn a_theme_is_imported_changed_and_deleted() {
        let place = Place::new();
        assert!(place.names().is_empty());
        let ocean = place.import(&text("Ocean", "dark")).unwrap();
        assert_eq!(ocean.id, "theme-ocean");
        assert!(!ocean.replaced);
        assert!(place.library.theme(&ocean.id).unwrap().dark);

        let again = place.import(&text("Ocean", "light")).unwrap();
        assert!(again.replaced);
        assert_eq!(again.id, ocean.id);
        assert!(!place.library.theme(&ocean.id).unwrap().dark);

        // Another name that gives the same file.
        let other = place.import(&text("ocean!", "dark")).unwrap();
        assert_eq!(other.id, "theme-ocean-2");
        place.import(&text("Aube", "light")).unwrap();
        assert_eq!(place.names(), ["Aube", "Ocean", "ocean!"]);

        place.library.delete(&ocean.id).unwrap();
        assert_eq!(place.names(), ["Aube", "ocean!"]);
        assert_eq!(place.library.theme(&ocean.id), None);
    }

    #[test]
    fn what_is_not_a_theme_is_not_kept() {
        let place = Place::new();
        assert!(matches!(place.import("hello"), Err(ImportError::Theme(_))));
        let large = format!("{}#{}", text("a", "dark"), "x".repeat(LARGEST as usize));
        assert!(matches!(place.import(&large), Err(ImportError::Io(_))));
        let missing = place.library.import(&place.dir.path().join("none.yaml"));
        assert!(matches!(missing, Err(ImportError::Io(_))));
        assert!(place.names().is_empty());
    }

    #[test]
    fn a_file_broken_since_is_listed_last_and_can_be_deleted() {
        let place = Place::new();
        let a = place.import(&text("A", "dark")).unwrap();
        place.import(&text("B", "dark")).unwrap();
        std::fs::write(place.library.path(&a.id), "broken").unwrap();
        assert_eq!(place.names(), ["B", "theme-a"]);
        assert_eq!(place.library.theme(&a.id), None);
        place.library.delete(&a.id).unwrap();
        assert_eq!(place.names(), ["B"]);
    }

    #[test]
    fn a_file_name_is_safe_whatever_the_theme_is_called() {
        for (name, id) in [
            ("Ocean Blue", "theme-ocean-blue"),
            ("../../CON", "theme-con"),
            ("Été", "theme-ete"),
            ("海", "theme"),
        ] {
            assert_eq!(file_id(name), id);
            assert_eq!(export_name(name), format!("{id}.yaml"));
        }
    }
}
