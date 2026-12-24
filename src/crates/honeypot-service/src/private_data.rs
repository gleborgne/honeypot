//! The data folder is made ours before anything is read from it. What another account of the
//! machine could have put there (a token of the API, a phone, an entry of Tailscale) is not
//! believed.

use honeypot_mobile::private_file::{self, Others, claim};
use honeypot_store::DataLayout;

use crate::mobile::{ENTRY_FILE, PHONES_FILE};

/// Never fails: a folder that cannot be secured is said in the log, and what decides who may come
/// in is made again.
pub fn secure(layout: &DataLayout) {
    let global = layout.global_dir();
    let mut kept = true;
    for (folder, others) in [
        (layout.root(), Others::MayRead),
        (global.as_path(), Others::Nothing),
    ] {
        match claim(folder, others) {
            Ok(was_ours) => kept &= was_ours,
            Err(error) => {
                tracing::error!(%error, folder = %folder.display(), "other accounts of this machine may write in the data folder");
                kept = false;
            }
        }
    }
    if kept {
        return;
    }
    let decides = [
        layout.api_token_file(),
        global.join(PHONES_FILE),
        global.join(ENTRY_FILE),
    ];
    for path in decides {
        match private_file::set_aside(&path) {
            Ok(true) => {
                tracing::warn!(path = %path.display(), "others could write this file: it is set aside");
            }
            Ok(false) => {}
            Err(error) => {
                tracing::error!(%error, path = %path.display(), "a file others could write stays");
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs::{Permissions, create_dir, metadata, set_permissions, write};
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    fn set(path: &Path, mode: u32) {
        set_permissions(path, Permissions::from_mode(mode)).expect("mode");
    }

    fn mode(path: &Path) -> u32 {
        metadata(path).expect("metadata").permissions().mode() & 0o777
    }

    /// A data folder with what decides who may come in, all of it written by us.
    fn data() -> (tempfile::TempDir, DataLayout) {
        let dir = tempfile::tempdir().expect("dir");
        let layout = DataLayout::new(dir.path().join("data"));
        secure(&layout);
        for path in decides(&layout) {
            write(&path, "{}").expect("written");
            set(&path, 0o600);
        }
        (dir, layout)
    }

    fn decides(layout: &DataLayout) -> [std::path::PathBuf; 3] {
        let global = layout.global_dir();
        [
            layout.api_token_file(),
            global.join(PHONES_FILE),
            global.join(ENTRY_FILE),
        ]
    }

    #[test]
    fn a_new_data_folder_is_ours_whatever_the_umask() {
        let (_dir, layout) = data();
        assert_eq!(mode(layout.root()) & 0o022, 0);
        assert_eq!(mode(&layout.global_dir()), 0o700);
        secure(&layout);
        assert!(decides(&layout).iter().all(|path| path.exists()));
    }

    #[test]
    fn what_waited_in_a_folder_open_to_others_is_not_believed() {
        for open in [
            |l: &DataLayout| l.global_dir(),
            |l: &DataLayout| l.root().to_path_buf(),
        ] {
            let (_dir, layout) = data();
            set(&open(&layout), 0o775);
            secure(&layout);
            assert_eq!(mode(&open(&layout)) & 0o022, 0);
            assert!(decides(&layout).iter().all(|path| !path.exists()));
        }
    }

    #[test]
    fn a_global_folder_left_by_the_journal_is_closed() {
        let dir = tempfile::tempdir().expect("dir");
        let layout = DataLayout::new(dir.path());
        create_dir(layout.global_dir()).expect("folder");
        set(&layout.global_dir(), 0o775);
        write(layout.global_events(), "").expect("journal");
        secure(&layout);
        assert_eq!(mode(&layout.global_dir()), 0o700);
        assert!(layout.global_events().exists(), "the journal stays");
    }
}
