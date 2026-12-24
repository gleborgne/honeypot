//! Files nobody else on this machine may read or replace: the phones, what the gateway owns, the
//! token of the API. On Windows the data folder sits in the profile of the person, which is
//! already private.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// What the other accounts of the machine may do in a folder of ours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Others {
    Nothing,
    MayRead,
}

/// Writes beside, then renames: a crash never leaves half a file. The folder of the file becomes
/// private too.
pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        claim(folder, Others::Nothing)?;
    }
    replace(path, bytes)
}

/// [`write`], in a folder that is left as it is.
pub fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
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

/// Reads a file nobody else could have written. `None`: there is none, or it is not to be
/// believed, and the log says why.
pub fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match trusted(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) if is_not_ours(&error) => {
            tracing::error!(path = %path.display(), "{error}: it is not read");
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

/// Takes a file nobody should believe out of the way. `false`: there is none.
pub fn set_aside(path: &Path) -> io::Result<bool> {
    let mut aside = path.as_os_str().to_owned();
    aside.push(".untrusted");
    match std::fs::rename(path, PathBuf::from(aside)) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

#[derive(Debug, thiserror::Error)]
#[error("another account of this machine could have written it")]
struct NotOurs;

fn is_not_ours(error: &io::Error) -> bool {
    error.get_ref().is_some_and(|inner| inner.is::<NotOurs>())
}

#[cfg(unix)]
mod unix {
    use std::fs::{DirBuilder, File, Metadata, Permissions};
    use std::io::{self, Read};
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    use std::path::Path;

    use super::{NotOurs, Others};

    fn is_mine(meta: &Metadata) -> bool {
        meta.uid() == rustix::process::geteuid().as_raw()
    }

    fn others_write(meta: &Metadata) -> bool {
        meta.mode() & 0o022 != 0
    }

    fn check(ours: bool) -> io::Result<()> {
        ours.then_some(()).ok_or_else(|| io::Error::other(NotOurs))
    }

    pub fn claim(folder: &Path, others: Others) -> io::Result<bool> {
        let kept = match others {
            Others::Nothing => 0o700,
            Others::MayRead => 0o755,
        };
        DirBuilder::new()
            .recursive(true)
            .mode(kept)
            .create(folder)?;
        let before = std::fs::metadata(folder)?;
        check(is_mine(&before))?;
        let mode = before.mode() & 0o777;
        if mode & !kept != 0 {
            std::fs::set_permissions(folder, Permissions::from_mode(mode & kept))?;
            // Some file systems say yes and change nothing.
            check(!others_write(&std::fs::metadata(folder)?))?;
        }
        Ok(!others_write(&before))
    }

    pub fn trusted(path: &Path) -> io::Result<Vec<u8>> {
        // A link leads where someone else decides.
        check(std::fs::symlink_metadata(path)?.is_file())?;
        if let Some(folder) = path.parent() {
            let folder = std::fs::metadata(folder)?;
            check(is_mine(&folder) && !others_write(&folder))?;
        }
        let mut file = File::open(path)?;
        let meta = file.metadata()?;
        check(is_mine(&meta) && !others_write(&meta))?;
        let mode = meta.mode() & 0o777;
        if mode & 0o077 != 0
            && let Err(error) = file.set_permissions(Permissions::from_mode(mode & 0o700))
        {
            tracing::warn!(%error, path = %path.display(), "other accounts of this machine may read it");
        }
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        Ok(bytes)
    }
}

/// Makes a folder ours, creating it if needed: the others can no longer add, rename or remove
/// anything there. `false`: until now they could, so what is in it may be theirs.
#[cfg(unix)]
pub fn claim(folder: &Path, others: Others) -> io::Result<bool> {
    unix::claim(folder, others)
}

#[cfg(unix)]
use unix::trusted;

#[cfg(not(unix))]
pub fn claim(folder: &Path, _: Others) -> io::Result<bool> {
    std::fs::create_dir_all(folder)?;
    Ok(true)
}

#[cfg(not(unix))]
fn trusted(path: &Path) -> io::Result<Vec<u8>> {
    std::fs::read(path)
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

    #[test]
    fn what_is_set_aside_is_no_longer_read() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("phones.json");
        assert!(!set_aside(&path).expect("nothing"));
        write(&path, b"one").expect("written");
        assert_eq!(read(&path).expect("read").as_deref(), Some(&b"one"[..]));
        assert!(set_aside(&path).expect("aside"));
        assert_eq!(read(&path).expect("read"), None);
        assert!(dir.path().join("phones.json.untrusted").exists());
    }

    #[cfg(unix)]
    mod modes {
        use super::*;
        use std::fs::{Permissions, create_dir, metadata, set_permissions};
        use std::os::unix::fs::PermissionsExt;

        fn mode(path: &Path) -> u32 {
            metadata(path).expect("metadata").permissions().mode() & 0o777
        }

        fn set(path: &Path, mode: u32) {
            set_permissions(path, Permissions::from_mode(mode)).expect("mode");
        }

        #[test]
        fn the_others_neither_read_nor_replace_it() {
            let dir = tempfile::tempdir().expect("dir");
            let folder = dir.path().join("global");
            create_dir(&folder).expect("folder");
            set(&folder, 0o775);
            let path = folder.join("phones.json");
            write(&path, b"one").expect("written");
            assert_eq!((mode(&folder), mode(&path)), (0o700, 0o600));
        }

        #[test]
        fn a_folder_says_whether_it_was_already_ours() {
            let dir = tempfile::tempdir().expect("dir");
            let folder = dir.path().join("a").join("global");
            assert!(claim(&folder, Others::Nothing).expect("made"));
            assert_eq!(mode(&folder), 0o700);
            for (was, others, ours, now) in [
                (0o755, Others::Nothing, true, 0o700),
                (0o775, Others::Nothing, false, 0o700),
                (0o757, Others::Nothing, false, 0o700),
                (0o755, Others::MayRead, true, 0o755),
                (0o777, Others::MayRead, false, 0o755),
            ] {
                set(&folder, was);
                assert_eq!(claim(&folder, others).expect("ours"), ours, "{was:o}");
                assert_eq!(mode(&folder), now, "{was:o}");
            }
        }

        #[test]
        fn what_others_could_write_is_not_read() {
            let dir = tempfile::tempdir().expect("dir");
            let path = dir.path().join("phones.json");
            write(&path, b"one").expect("written");
            let read = || read(&path).expect("read");
            // Read by others once, never written: it is ours, and no longer theirs to read.
            set(&path, 0o644);
            assert!(read().is_some());
            assert_eq!(mode(&path), 0o600);
            for open in [0o660, 0o602] {
                set(&path, open);
                assert_eq!(read(), None, "{open:o}");
            }
            set(&path, 0o600);
            set(dir.path(), 0o770);
            assert_eq!(read(), None, "they can put another one in its place");
            set(dir.path(), 0o700);
            assert!(read().is_some());
            let real = dir.path().join("real.json");
            std::fs::rename(&path, &real).expect("moved");
            std::os::unix::fs::symlink(&real, &path).expect("link");
            assert_eq!(read(), None, "a link");
        }
    }
}
