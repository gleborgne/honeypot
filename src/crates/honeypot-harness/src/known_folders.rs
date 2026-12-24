//! The folders where the person already used Claude Code or Codex, to propose them as projects.
//!
//! Only names and dates are read: the list of folders Claude Code keeps, the date of its
//! conversation files, and the folder written on the first line of those of Codex. The
//! conversations themselves are not read, and nothing leaves the machine.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use honeypot_core::HarnessKind;

use crate::account::home_dir;

/// Newest conversations of Codex looked at: older ones only repeat the same folders.
const CODEX_SESSIONS: usize = 300;

/// The first line of a Codex conversation holds its instructions too.
const CODEX_FIRST_LINE: u64 = 1024 * 1024;

/// A folder where an agent worked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownFolder {
    pub path: PathBuf,
    /// The agent used last in it.
    pub harness: HarnessKind,
    /// When it was used last; `None`: not known.
    pub used: Option<SystemTime>,
}

/// Where the agents keep what they know.
#[derive(Debug, Clone, Default)]
pub struct Sources {
    /// The home folder: never a project.
    pub home: Option<PathBuf>,
    /// The `.claude.json` file.
    pub claude_config: Option<PathBuf>,
    /// The folder of the conversations of Claude Code.
    pub claude_projects: Option<PathBuf>,
    /// The folder of the conversations of Codex.
    pub codex_sessions: Option<PathBuf>,
    /// What is inside is never a project: temporary files, data of programs.
    pub skipped: Vec<PathBuf>,
}

impl Sources {
    /// Those of this machine.
    pub fn of_this_machine() -> Self {
        let var = |name: &str| {
            std::env::var_os(name)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let home = home_dir();
        let in_home = |name: &str| home.as_ref().map(|home| home.join(name));
        let claude = var("CLAUDE_CONFIG_DIR");
        let codex = var("CODEX_HOME").or_else(|| in_home(".codex"));
        let mut skipped = vec![std::env::temp_dir()];
        skipped.extend(in_home(if cfg!(windows) { "AppData" } else { ".cache" }));
        skipped.extend(in_home(".claude"));
        skipped.extend(codex.clone());
        Self {
            claude_config: match &claude {
                Some(dir) => Some(dir.join(".claude.json")),
                None => in_home(".claude.json"),
            },
            claude_projects: claude
                .or_else(|| in_home(".claude"))
                .map(|d| d.join("projects")),
            codex_sessions: codex.map(|dir| dir.join("sessions")),
            home,
            skipped,
        }
    }
}

/// The folders found, the ones used last first. Folders of one repository are one, and so are its
/// worktrees. Reads the disk.
pub fn known_folders(sources: &Sources) -> Vec<KnownFolder> {
    let skipped: Vec<String> = sources
        .skipped
        .iter()
        .map(|path| key(&real(path).unwrap_or_else(|| path.clone())))
        .collect();
    let home = sources.home.as_deref();
    let home = home.map(|home| key(&real(home).unwrap_or_else(|| home.to_owned())));
    let mut found: BTreeMap<String, KnownFolder> = BTreeMap::new();
    for folder in claude_folders(sources)
        .into_iter()
        .chain(codex_folders(sources))
    {
        let Some(path) = real(&folder.path).map(|path| project_of(&path)) else {
            continue;
        };
        let id = key(&path);
        let inside = |dir: &String| id == *dir || id.starts_with(&format!("{dir}/"));
        // The home folder, the ones above it, and a whole disk.
        let too_wide = path.parent().is_none()
            || home
                .as_ref()
                .is_some_and(|home| *home == id || home.starts_with(&format!("{id}/")));
        if too_wide || skipped.iter().any(inside) {
            continue;
        }
        let folder = KnownFolder { path, ..folder };
        match found.get_mut(&id) {
            Some(known) if known.used >= folder.used => {}
            Some(known) => *known = folder,
            None => {
                found.insert(id, folder);
            }
        }
    }
    let mut found: Vec<KnownFolder> = found.into_values().collect();
    found.sort_by_key(|folder| std::cmp::Reverse(folder.used));
    found
}

/// The path as the disk writes it; `None` when it is not a folder any more.
fn real(path: &Path) -> Option<PathBuf> {
    let path = std::fs::canonicalize(path).ok().filter(|p| p.is_dir())?;
    let text = path.to_string_lossy();
    // Windows: `\\?\C:\x` is `C:\x`. A network path keeps its long form out of the list.
    match text.strip_prefix(r"\\?\UNC\") {
        Some(share) => Some(PathBuf::from(format!(r"\\{share}"))),
        None => Some(PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text))),
    }
}

/// What tells two folders apart.
fn key(path: &Path) -> String {
    let text = path.to_string_lossy();
    let text = if cfg!(windows) {
        text.replace('\\', "/").to_lowercase()
    } else {
        text.into_owned()
    };
    text.trim_end_matches('/').to_owned()
}

/// The repository a folder is in, else the folder itself. A worktree leads to its repository.
fn project_of(path: &Path) -> PathBuf {
    for dir in path.ancestors() {
        let git = dir.join(".git");
        if git.is_dir() {
            return dir.to_owned();
        }
        if git.is_file() {
            return main_repo(&git).unwrap_or_else(|| dir.to_owned());
        }
    }
    path.to_owned()
}

/// `gitdir: <repo>/.git/worktrees/<name>` → `<repo>`. Anything else (a submodule) is itself.
fn main_repo(git_file: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(git_file).ok()?;
    let target = text.lines().next()?.strip_prefix("gitdir:")?.trim();
    let target = git_file.parent()?.join(target);
    let worktrees = target.parent()?;
    let git = worktrees.parent()?;
    let is_worktree = worktrees.file_name()? == "worktrees" && git.file_name()? == ".git";
    is_worktree.then(|| real(git.parent()?)).flatten()
}

fn claude_folders(sources: &Sources) -> Vec<KnownFolder> {
    let read = || {
        let text = std::fs::read_to_string(sources.claude_config.as_ref()?).ok()?;
        let config: serde_json::Value = serde_json::from_str(&text).ok()?;
        let projects = config.get("projects")?.as_object()?;
        Some(projects.keys().map(PathBuf::from).collect::<Vec<_>>())
    };
    let paths = read().unwrap_or_default();
    let used = |path: &Path| {
        // Claude Code names the folder of the conversations after the path.
        let name: String = path
            .to_string_lossy()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        newest_file(&sources.claude_projects.as_ref()?.join(name))
    };
    let folder = |path: PathBuf| KnownFolder {
        used: used(&path),
        path,
        harness: HarnessKind::Claude,
    };
    paths.into_iter().map(folder).collect()
}

fn newest_file(dir: &Path) -> Option<SystemTime> {
    let entries = std::fs::read_dir(dir).ok()?.flatten();
    entries
        .filter_map(|entry| entry.metadata().ok())
        .filter(std::fs::Metadata::is_file)
        .filter_map(|meta| meta.modified().ok())
        .max()
}

fn codex_folders(sources: &Sources) -> Vec<KnownFolder> {
    let mut files = Vec::new();
    if let Some(dir) = &sources.codex_sessions {
        newest_sessions(dir, 3, &mut files);
    }
    let read = |file: PathBuf| {
        let opened = std::fs::File::open(&file).ok()?;
        let used = opened.metadata().ok()?.modified().ok();
        let mut line = String::new();
        BufReader::new(opened.take(CODEX_FIRST_LINE))
            .read_line(&mut line)
            .ok()?;
        let first: serde_json::Value = serde_json::from_str(&line).ok()?;
        Some(KnownFolder {
            path: first.pointer("/payload/cwd")?.as_str()?.into(),
            harness: HarnessKind::Codex,
            used,
        })
    };
    files.into_iter().filter_map(read).collect()
}

/// The conversations of Codex are in `<year>/<month>/<day>/`: the last days come first.
fn newest_sessions(dir: &Path, depth: usize, files: &mut Vec<PathBuf>) {
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let mut paths: Vec<PathBuf> = entries.map(|entry| entry.path()).collect();
    paths.sort_by(|a, b| b.cmp(a));
    for path in paths {
        if files.len() >= CODEX_SESSIONS {
            return;
        }
        if depth > 0 {
            newest_sessions(&path, depth - 1, files);
        } else if path.extension().is_some_and(|ext| ext == "jsonl") {
            files.push(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Duration;

    use super::*;

    struct Machine {
        dir: tempfile::TempDir,
    }

    impl Machine {
        fn new() -> Self {
            Self {
                dir: tempfile::tempdir().unwrap(),
            }
        }

        fn folder(&self, name: &str) -> PathBuf {
            let path = self.dir.path().join(name);
            fs::create_dir_all(&path).unwrap();
            path
        }

        fn sources(&self) -> Sources {
            Sources {
                home: Some(self.folder("home")),
                claude_config: Some(self.dir.path().join("home/.claude.json")),
                claude_projects: Some(self.folder("home/.claude/projects")),
                codex_sessions: Some(self.folder("home/.codex/sessions")),
                skipped: vec![self.folder("home/data")],
            }
        }

        fn claude_knows(&self, folders: &[&Path]) {
            let projects: serde_json::Map<String, serde_json::Value> = folders
                .iter()
                .map(|f| (f.display().to_string(), serde_json::json!({})))
                .collect();
            let text = serde_json::json!({ "projects": projects }).to_string();
            fs::write(self.folder("home").join(".claude.json"), text).unwrap();
        }

        fn codex_worked_in(&self, folder: &Path, day: &str, ago: Duration) {
            let first = serde_json::json!({ "payload": { "cwd": folder } });
            let dir = self.folder(&format!("home/.codex/sessions/2026/11/{day}"));
            let path = dir.join("rollout-1.jsonl");
            fs::write(&path, format!("{first}\nnot read")).unwrap();
            let file = fs::File::options().write(true).open(path).unwrap();
            file.set_modified(SystemTime::now() - ago).unwrap();
        }
    }

    fn names(found: &[KnownFolder]) -> Vec<&str> {
        let name = |f: &KnownFolder| f.path.file_name()?.to_str().map(str::to_owned);
        let names: Vec<String> = found.iter().filter_map(name).collect();
        names.into_iter().map(|n| &*n.leak()).collect()
    }

    #[test]
    fn folders_of_both_agents_come_the_last_used_first() {
        let m = Machine::new();
        let (shop, blog, api) = (m.folder("shop"), m.folder("blog"), m.folder("api"));
        m.claude_knows(&[&shop, &blog, &m.dir.path().join("gone")]);
        m.codex_worked_in(&api, "02", Duration::from_secs(60));
        m.codex_worked_in(&blog, "01", Duration::from_secs(3600));
        let found = known_folders(&m.sources());
        assert_eq!(names(&found), ["api", "blog", "shop"]);
        assert_eq!(found[1].harness, HarnessKind::Codex);
        assert_eq!(
            (found[2].harness, found[2].used),
            (HarnessKind::Claude, None)
        );
    }

    #[test]
    fn the_date_of_claude_comes_from_its_conversations() {
        let m = Machine::new();
        let shop = m.folder("my.shop");
        m.claude_knows(&[&shop]);
        let name = shop
            .display()
            .to_string()
            .replace(|c: char| !c.is_ascii_alphanumeric(), "-");
        let talks = m.folder(&format!("home/.claude/projects/{name}"));
        fs::write(talks.join("a.jsonl"), "").unwrap();
        assert!(known_folders(&m.sources())[0].used.is_some());
    }

    #[test]
    fn a_repository_is_one_project_with_its_subfolders_and_worktrees() {
        let m = Machine::new();
        let shop = m.folder("shop");
        m.folder("shop/.git/worktrees/fix");
        let (sub, tree) = (m.folder("shop/src/deep"), m.folder("trees/fix"));
        let link = shop.join(".git/worktrees/fix");
        fs::write(tree.join(".git"), format!("gitdir: {}\n", link.display())).unwrap();
        m.claude_knows(&[&sub, &tree]);
        assert_eq!(names(&known_folders(&m.sources())), ["shop"]);
    }

    #[test]
    fn the_home_folder_and_data_of_programs_are_not_projects() {
        let m = Machine::new();
        let (home, data) = (m.folder("home"), m.folder("home/data/x"));
        m.claude_knows(&[&home, &data, m.dir.path(), &m.folder("home/work")]);
        assert_eq!(names(&known_folders(&m.sources())), ["work"]);
    }

    #[test]
    fn nothing_is_known_without_any_agent() {
        assert!(known_folders(&Sources::default()).is_empty());
    }
}
