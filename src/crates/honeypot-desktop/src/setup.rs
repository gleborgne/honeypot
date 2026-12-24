//! First launch: choose or create the root folder (spec §4), before the service runs.
//!
//! The service cannot start without a root folder, so the onboarding screen writes it straight
//! to the machine settings of the data folder (the same file `PUT /settings` writes), then asks
//! the supervisor to start the service. No UI here.

use std::path::{Path, PathBuf};

use honeypot_config::{Engine, ScaffoldError, Team, scaffold_root_for, templates};
use honeypot_core::concierge::CONCIERGE_AGENT;
use honeypot_store::{DataLayout, MachineSettings};

/// Folders of a root folder: one of them must be there.
const ROOT_MARKERS: [&str; 3] = ["agents", "orchestrations", "projects"];

/// Why a folder cannot become the root folder. [`Self::message`] gives the translated text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetupError {
    Empty,
    NotAbsolute(PathBuf),
    Missing(PathBuf),
    NotAFolder(PathBuf),
    /// A folder without `agents/`, `orchestrations/` or `projects/`.
    NotARoot(PathBuf),
    /// A file the new root folder needs is already there.
    Exists(PathBuf),
    Io(String),
}

impl SetupError {
    pub fn message(&self) -> String {
        let tr = honeypot_i18n::translate;
        let path = |p: &Path| ("path", p.display().to_string());
        match self {
            Self::Empty => tr("ui.onboarding.error.empty", &[]),
            Self::NotAbsolute(p) => tr("ui.onboarding.error.not_absolute", &[path(p)]),
            Self::Missing(p) => tr("ui.onboarding.error.missing", &[path(p)]),
            Self::NotAFolder(p) => tr("ui.onboarding.error.not_a_folder", &[path(p)]),
            Self::NotARoot(p) => tr("ui.onboarding.error.not_a_root", &[path(p)]),
            Self::Exists(p) => tr("ui.onboarding.error.exists", &[path(p)]),
            Self::Io(detail) => tr("ui.onboarding.error.io", &[("detail", detail.clone())]),
        }
    }
}

/// Where a new root folder goes by default: `HoneyPot` in the user's home folder.
pub fn default_new_root() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .filter(|h| !h.is_empty())
        .map(|home| PathBuf::from(home).join("HoneyPot"))
}

/// The new root folder for a folder chosen in the picker: the folder itself when it is empty,
/// else a `HoneyPot` folder inside it.
pub fn new_root_in(chosen: &Path) -> PathBuf {
    let empty = std::fs::read_dir(chosen).is_ok_and(|mut entries| entries.next().is_none());
    if empty {
        chosen.to_path_buf()
    } else {
        chosen.join("HoneyPot")
    }
}

/// The typed path, trimmed of spaces and quotes (pasted from Explorer).
fn parse(text: &str) -> Result<PathBuf, SetupError> {
    let text = text.trim().trim_matches('"').trim();
    if text.is_empty() {
        return Err(SetupError::Empty);
    }
    let path = PathBuf::from(text);
    if !path.is_absolute() {
        return Err(SetupError::NotAbsolute(path));
    }
    Ok(path)
}

/// Checks that an existing folder is a root folder.
pub fn check_existing(text: &str) -> Result<PathBuf, SetupError> {
    let path = parse(text)?;
    if !path.exists() {
        return Err(SetupError::Missing(path));
    }
    if !path.is_dir() {
        return Err(SetupError::NotAFolder(path));
    }
    if !ROOT_MARKERS.iter().any(|m| path.join(m).is_dir()) {
        return Err(SetupError::NotARoot(path));
    }
    Ok(path)
}

/// Creates a working root folder (`honeypot init`). Nothing is overwritten.
pub fn create(text: &str) -> Result<PathBuf, SetupError> {
    create_for(text, &Team::default())
}

/// [`create`], with the agents the person chose.
pub fn create_for(text: &str, team: &Team) -> Result<PathBuf, SetupError> {
    let path = parse(text)?;
    match scaffold_root_for(&path, team) {
        Ok(_) => Ok(path),
        Err(ScaffoldError::Exists(file)) => Err(SetupError::Exists(file)),
        Err(ScaffoldError::NotADirectory(p)) => Err(SetupError::NotAFolder(p)),
        Err(e @ ScaffoldError::Io { .. }) => Err(SetupError::Io(e.to_string())),
    }
}

/// Gives an existing root folder a concierge. One that is there already is kept.
pub fn add_concierge(root: &Path, engine: &Engine) -> Result<(), SetupError> {
    let io = |e: std::io::Error| SetupError::Io(e.to_string());
    let agents = root.join("agents");
    let file = agents.join(format!("{CONCIERGE_AGENT}.yaml"));
    if file.exists() || file.with_extension("yml").exists() {
        return Ok(());
    }
    std::fs::create_dir_all(&agents).map_err(io)?;
    let text = templates::concierge_agent(engine.harness, engine.model.as_deref(), None);
    std::fs::write(file, text).map_err(io)
}

/// Saves `root` as the root folder of this machine, and whether the concierge works (`None`: as
/// it is); the other settings are kept.
pub fn save_root(
    layout: &DataLayout,
    root: &Path,
    concierge: Option<bool>,
) -> Result<(), SetupError> {
    let mut settings = MachineSettings::load(layout).unwrap_or_default();
    settings.root = Some(root.to_path_buf());
    if let Some(on) = concierge {
        settings.concierge.enabled = on;
    }
    settings
        .save(layout)
        .map_err(|e| SetupError::Io(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_root_folder_is_created_then_recognised() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("HoneyPot");
        let text = format!("  \"{}\" ", root.display());
        assert_eq!(create(&text), Ok(root.clone()));
        assert!(root.join("agents").is_dir());
        assert_eq!(
            check_existing(&root.display().to_string()),
            Ok(root.clone())
        );
        // A second time: nothing is overwritten.
        assert!(matches!(create(&text), Err(SetupError::Exists(_))));
        // The picker: an empty folder is used as is, a full one gets a `HoneyPot` folder.
        let empty = dir.path().join("empty");
        std::fs::create_dir(&empty).unwrap();
        assert_eq!(new_root_in(&empty), empty);
        assert_eq!(new_root_in(dir.path()), dir.path().join("HoneyPot"));
    }

    #[test]
    fn wrong_folders_are_refused_with_a_reason() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(check_existing("  "), Err(SetupError::Empty));
        assert!(matches!(
            check_existing("relative/path"),
            Err(SetupError::NotAbsolute(_))
        ));
        let missing = dir.path().join("missing");
        assert_eq!(
            check_existing(&missing.display().to_string()),
            Err(SetupError::Missing(missing))
        );
        let plain = dir.path().join("plain");
        std::fs::create_dir(&plain).unwrap();
        assert_eq!(
            check_existing(&plain.display().to_string()),
            Err(SetupError::NotARoot(plain.clone()))
        );
        let file = dir.path().join("file.txt");
        std::fs::write(&file, "x").unwrap();
        assert_eq!(
            check_existing(&file.display().to_string()),
            Err(SetupError::NotAFolder(file))
        );
        // Every reason has a text in both languages.
        for lang in ["en", "fr"] {
            let text = honeypot_i18n::translate_in(lang, "ui.onboarding.error.not_a_root", &[]);
            assert_ne!(text, "ui.onboarding.error.not_a_root");
        }
        assert!(!SetupError::NotARoot(plain).message().is_empty());
    }

    #[test]
    fn the_root_is_saved_in_the_machine_settings() {
        let dir = tempfile::tempdir().unwrap();
        let layout = DataLayout::new(dir.path().join("data"));
        let kept = MachineSettings {
            language: Some("fr".into()),
            ..MachineSettings::default()
        };
        kept.save(&layout).unwrap();
        let root = dir.path().join("root");
        save_root(&layout, &root, None).unwrap();
        let saved = MachineSettings::load(&layout).unwrap();
        assert!(saved.concierge.enabled);
        assert_eq!(saved.root, Some(root));
        assert_eq!(saved.language.as_deref(), Some("fr"));
        save_root(&layout, &dir.path().join("other"), Some(false)).unwrap();
        let saved = MachineSettings::load(&layout).unwrap();
        assert!(!saved.concierge.enabled);
    }

    #[test]
    fn the_concierge_of_a_folder_is_never_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("agents").join("concierge.yaml");
        let small = Engine {
            harness: honeypot_core::HarnessKind::Claude,
            model: Some("haiku".into()),
        };
        add_concierge(dir.path(), &small).unwrap();
        assert!(std::fs::read_to_string(&file).unwrap().contains("haiku"));
        std::fs::write(&file, "mine").unwrap();
        add_concierge(dir.path(), &small).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "mine");
    }
}
