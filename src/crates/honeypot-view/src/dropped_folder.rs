//! A folder dropped on the app, to become a project: its name, and whether it is known already.

use std::path::{Path, PathBuf};

/// The folders among dropped paths, each once. Reads the disk.
pub fn folders(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    for path in paths.iter().filter(|p| p.is_dir()) {
        if !found.iter().any(|f| same_folder(f, path)) {
            found.push(path.clone());
        }
    }
    found
}

/// The name proposed for the project: the one of the folder; the whole path for a drive.
pub fn name_of(path: &Path) -> String {
    match path.file_name() {
        Some(name) => name.to_string_lossy().into_owned(),
        None => path.display().to_string(),
    }
}

/// Do two paths name the same folder? Compared as text: `/` or `\`, with or without the last
/// one, and on Windows whatever the case.
pub fn same_folder(a: &Path, b: &Path) -> bool {
    fn plain(path: &Path) -> String {
        let text = path.display().to_string();
        if !cfg!(windows) {
            return text.trim_end_matches('/').to_owned();
        }
        let text = text.replace('\\', "/").to_lowercase();
        text.trim_end_matches('/').to_owned()
    }
    plain(a) == plain(b)
}

/// Is the folder a git repository, or inside one? Reads the disk.
pub fn in_git(path: &Path) -> bool {
    path.ancestors().any(|dir| dir.join(".git").exists())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_takes_the_name_of_its_folder() {
        assert_eq!(name_of(Path::new("code/my site")), "my site");
        assert_eq!(name_of(Path::new("code/api/")), "api");
        assert_eq!(name_of(Path::new("/")), "/");
    }

    #[test]
    fn a_folder_is_known_however_its_path_is_written() {
        let same = |a: &str, b: &str| same_folder(Path::new(a), Path::new(b));
        assert!(same("/code/api", "/code/api/"));
        assert!(!same("/code/api", "/code/api2"));
        if cfg!(windows) {
            assert!(same(r"C:\Code\Api", "c:/code/api/"));
        }
    }

    #[test]
    fn files_are_left_out_and_a_folder_counts_once() {
        let here = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let paths = [here.join("Cargo.toml"), here.clone(), here.clone()];
        assert_eq!(folders(&paths), [here]);
    }
}
