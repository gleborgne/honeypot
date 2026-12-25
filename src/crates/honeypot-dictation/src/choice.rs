//! The model and the microphone the person chose.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::models::{KNOWN, Model, installed, known, model_files};

/// Kept with the other choices of the window. The models that HoneyPot downloads are in a folder
/// named here `models`, one folder each, named after [`Model::id`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choice {
    /// The id of a model of [`KNOWN`].
    pub model: Option<String>,
    /// A model of the person, anywhere on the disk.
    pub folder: Option<PathBuf>,
    /// The model of `folder` is the one to use.
    pub own: bool,
    /// The id of a microphone; `None`: the one the system prefers.
    pub microphone: Option<String>,
}

/// The model that writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InUse {
    Known(&'static Model),
    Own(PathBuf),
}

impl InUse {
    pub fn folder(&self, models: &Path) -> PathBuf {
        match self {
            Self::Known(model) => models.join(model.id),
            Self::Own(folder) => folder.clone(),
        }
    }
}

impl Choice {
    /// The chosen model, or another one that is there when it is gone. `None`: there is none.
    pub fn in_use(&self, models: &Path) -> Option<InUse> {
        let there = |model: &&Model| installed(model, &models.join(model.id));
        let own = || {
            self.folder
                .clone()
                .filter(|folder| model_files(folder).is_some())
                .map(InUse::Own)
        };
        if self.own
            && let Some(own) = own()
        {
            return Some(own);
        }
        self.model
            .as_deref()
            .and_then(known)
            .filter(there)
            .or_else(|| KNOWN.iter().find(there))
            .map(InUse::Known)
            .or_else(own)
    }

    pub fn use_known(&mut self, id: &str) {
        self.model = Some(id.to_owned());
        self.own = false;
    }

    pub fn use_own(&mut self, folder: PathBuf) {
        self.folder = Some(folder);
        self.own = true;
    }

    /// The files stay on the disk.
    pub fn forget_own(&mut self) {
        self.folder = None;
        self.own = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn install(models: &Path, model: &Model) {
        let folder = models.join(model.id);
        std::fs::create_dir_all(&folder).unwrap();
        for file in model.files {
            let there = std::fs::File::create(folder.join(file.name)).unwrap();
            there.set_len(file.size).unwrap();
        }
    }

    fn own_model(folder: &Path) {
        std::fs::create_dir_all(folder).unwrap();
        for file in ["encoder.onnx", "decoder.onnx", "tokens.txt"] {
            std::fs::write(folder.join(file), "x").unwrap();
        }
    }

    #[test]
    fn nothing_is_used_until_a_model_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let mut choice = Choice::default();
        assert_eq!(choice.in_use(dir.path()), None);
        choice.use_known(KNOWN[1].id);
        assert_eq!(choice.in_use(dir.path()), None);
    }

    #[test]
    fn the_folder_of_the_person_wins_until_another_is_chosen_or_it_goes() {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("mine");
        own_model(&own);
        install(dir.path(), &KNOWN[1]);
        let mut choice = Choice::default();
        assert_eq!(choice.in_use(dir.path()), Some(InUse::Known(&KNOWN[1])));
        choice.use_own(own.clone());
        assert_eq!(choice.in_use(dir.path()), Some(InUse::Own(own.clone())));
        choice.use_known(KNOWN[1].id);
        assert_eq!(choice.in_use(dir.path()), Some(InUse::Known(&KNOWN[1])));
        choice.use_own(own.clone());
        std::fs::remove_dir_all(own).unwrap();
        assert_eq!(choice.in_use(dir.path()), Some(InUse::Known(&KNOWN[1])));
    }

    #[test]
    fn a_choice_saved_by_an_older_version_still_reads() {
        assert_eq!(
            serde_json::from_str::<Choice>("{}").unwrap(),
            Choice::default()
        );
    }
}
