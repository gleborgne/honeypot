//! `machine.json`: who this machine is, for an app that talks to several of them.
//!
//! The id is made once and never changes: the app recognizes a machine by it, whatever address
//! it is reached at. The file is apart from the settings, which the app rewrites as a whole.

use std::io;

use honeypot_core::MachineId;
use serde::{Deserialize, Serialize};

use crate::{DataLayout, read_json, write_json};

/// What a service says of the machine it runs on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineIdentity {
    pub id: MachineId,
    /// What the person calls it. At first, the name of the computer.
    pub name: String,
}

impl MachineIdentity {
    /// Reads the file, or makes it with `default_name`. A file that does not parse is kept
    /// beside, and the machine gets a new id. A file that cannot be read is an error: a new id
    /// would hide a passing problem.
    pub fn load_or_create(
        layout: &DataLayout,
        default_name: impl FnOnce() -> String,
    ) -> io::Result<Self> {
        let path = layout.root().join("machine.json");
        match read_json(&path) {
            Ok(Some(identity)) => return Ok(identity),
            Ok(None) => {}
            Err(e) if is_malformed(&e) => {
                let kept = path.with_extension("json.broken");
                tracing::error!(error = %e, kept = %kept.display(), "the machine file does not read");
                std::fs::copy(&path, &kept)?;
            }
            Err(e) => return Err(e),
        }
        let identity = Self {
            id: MachineId::new(),
            name: default_name(),
        };
        write_json(&path, &identity)?;
        Ok(identity)
    }
}

/// The kinds `serde_json` errors turn into.
fn is_malformed(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_id_is_made_once() {
        let dir = tempfile::tempdir().unwrap();
        let layout = DataLayout::new(dir.path().join("data"));
        let first = MachineIdentity::load_or_create(&layout, || "tower".into()).unwrap();
        assert_eq!(first.name, "tower");
        let again = MachineIdentity::load_or_create(&layout, || "renamed".into()).unwrap();
        assert_eq!(again, first);
    }

    #[test]
    fn a_broken_file_is_kept_beside() {
        let dir = tempfile::tempdir().unwrap();
        let layout = DataLayout::new(dir.path());
        for broken in ["{", "", r#"{"name": 3}"#] {
            std::fs::write(dir.path().join("machine.json"), broken).unwrap();
            let made = MachineIdentity::load_or_create(&layout, || "tower".into()).unwrap();
            assert_eq!(made.name, "tower");
            let kept = std::fs::read_to_string(dir.path().join("machine.json.broken")).unwrap();
            assert_eq!(kept, broken);
        }
    }
}
