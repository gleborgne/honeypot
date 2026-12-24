//! Files nobody else on this machine may read or replace: the phones, and what the gateway owns.
//! On Windows the data folder sits in the profile of the person, which is already private.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

/// Writes beside, then renames: a crash never leaves half a file. The folder of the file becomes
/// private too.
pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
        restrict(folder)?;
    }
    let beside = path.with_extension("json.new");
    let written = create(&beside).and_then(|mut file| {
        file.write_all(bytes)?;
        file.sync_all()
    });
    let done = written.and_then(|()| std::fs::rename(&beside, path));
    if done.is_err() {
        let _ = std::fs::remove_file(&beside);
    }
    done
}

/// A file of our own: one that waits under this name (a crash, or a link put there) is removed,
/// never written into.
fn create(path: &Path) -> io::Result<File> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// Takes a file or a folder away from the other accounts of the machine.
#[cfg(unix)]
pub fn restrict(path: &Path) -> io::Result<()> {
    mask(path, 0o700)
}

/// Keeps the other accounts from adding, renaming or removing anything in a folder.
#[cfg(unix)]
pub fn only_we_write(folder: &Path) -> io::Result<()> {
    mask(folder, 0o755)
}

#[cfg(unix)]
fn mask(path: &Path, kept: u32) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(path)?.permissions().mode() & 0o777;
    if mode & !kept == 0 {
        return Ok(());
    }
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode & kept))
}

#[cfg(not(unix))]
pub fn restrict(_: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(not(unix))]
pub fn only_we_write(_: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_left_by_a_crash_is_replaced() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("phones.json");
        std::fs::write(dir.path().join("phones.json.new"), "half a li").expect("left");
        write(&path, b"one").expect("written");
        write(&path, b"two").expect("written again");
        assert_eq!(std::fs::read(&path).expect("read"), b"two");
        assert!(!dir.path().join("phones.json.new").exists());
    }

    #[test]
    fn what_was_not_written_leaves_nothing_beside() {
        let dir = tempfile::tempdir().expect("dir");
        // A folder where the file should be: the rename fails.
        let path = dir.path().join("phones.json");
        std::fs::create_dir(&path).expect("folder");
        std::fs::write(path.join("x"), "x").expect("full");
        assert!(write(&path, b"one").is_err());
        assert!(!dir.path().join("phones.json.new").exists());
    }

    #[cfg(unix)]
    #[test]
    fn the_others_neither_read_nor_replace_it() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| {
            let meta = std::fs::metadata(path).expect("metadata");
            meta.permissions().mode() & 0o777
        };
        let dir = tempfile::tempdir().expect("dir");
        let folder = dir.path().join("global");
        std::fs::create_dir(&folder).expect("folder");
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o775)).expect("mode");
        let path = folder.join("phones.json");
        write(&path, b"one").expect("written");
        assert_eq!((mode(&folder), mode(&path)), (0o700, 0o600));
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o777)).expect("mode");
        only_we_write(&folder).expect("masked");
        assert_eq!(mode(&folder), 0o755);
    }
}
