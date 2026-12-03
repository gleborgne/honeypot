//! Writing the root folder from the app: projects, agents, orchestrations, `AGENTS.md`, learned
//! permissions.
//!
//! The YAML files stay the source of truth: the app edits them in place, the way a person with a
//! text editor would. Every write follows the same rules:
//!
//! - **Atomic**: the new content goes to a temporary file of the same folder, which is then
//!   renamed over the target. A reader (the root watcher, OneDrive, an editor) sees the old file
//!   or the new one, never half of it. A rename refused for a moment (a sync client holding the
//!   file) is retried.
//! - **Validated first**: the candidate is parsed, then checked with [`crate::validate`] against
//!   the catalog with the candidate in place. An error refuses the write with structured
//!   diagnostics ([`Located`]: message key, arguments, line and column when known).
//! - **Optimistic concurrency**: a read returns a content hash ([`content_hash`]); a write gives
//!   the hash it started from and is refused ([`WriteError::Conflict`]) when the file changed.
//! - **Header kept**: the `# yaml-language-server: $schema=` line is kept; new files get one that
//!   points to `<root>/schemas/`, which [`ensure_schemas`] fills with the published schemas.
//! - **Comments kept where practical**: a structured edit of an existing file (project, agent)
//!   is a targeted patch of the top-level keys that changed ([`render_document`]). The other
//!   keys keep their exact text, comments included. Comments *inside* a changed key's block are
//!   lost, and so are all comments when the file has a shape the patcher does not handle (flow
//!   style, several documents): then the whole file is rewritten, only its leading comment lines
//!   (header) kept. Orchestrations are edited as raw text: nothing is lost.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_yaml_ng::{Mapping, Value as Yaml};
use sha2::{Digest, Sha256};

use crate::loader::{
    Catalog, ConfigFile, Diagnostic, PROJECT_FILE, PROJECTS_DIR, ProjectEntry, Severity,
};
use crate::model::{AgentDef, Orchestration, PermissionPolicy, PermissionRule, ProjectConfig};
use crate::templates;
use crate::validate::validate;

/// First characters of the line that tells YAML editors which JSON schema applies.
pub const SCHEMA_HEADER: &str = "# yaml-language-server: $schema=";
/// Folder of the root folder holding the published JSON schemas (written by [`ensure_schemas`]).
pub const SCHEMAS_DIR: &str = "schemas";
/// Folder of agent definitions (root folder and project home folders).
pub const AGENTS_DIR: &str = "agents";
/// Folder of orchestrations (root folder and project home folders).
pub const ORCHESTRATIONS_DIR: &str = "orchestrations";
/// The project's system prompt, in its home folder (spec §4).
pub const PROJECT_PROMPT_FILE: &str = "AGENTS.md";

/// The three kinds of YAML files of the root folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Agent,
    Orchestration,
    Project,
}

impl FileKind {
    /// File name of the JSON schema of this kind (see [`crate::schema::all`]).
    pub fn schema_file(self) -> &'static str {
        match self {
            Self::Agent => "agent.schema.json",
            Self::Orchestration => "orchestration.schema.json",
            Self::Project => "project.schema.json",
        }
    }
}

// ---------------------------------------------------------------------------
// Diagnostics with a position
// ---------------------------------------------------------------------------

/// A [`Diagnostic`] with its position in the text, when it is known (1-based).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Located {
    pub diagnostic: Diagnostic,
    pub line: Option<usize>,
    pub column: Option<usize>,
}

impl Located {
    pub fn new(diagnostic: Diagnostic) -> Self {
        Self {
            diagnostic,
            line: None,
            column: None,
        }
    }

    pub fn is_error(&self) -> bool {
        self.diagnostic.severity == Severity::Error
    }
}

// ---------------------------------------------------------------------------
// Errors and results
// ---------------------------------------------------------------------------

#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    /// The file changed since the client read it (or appeared / vanished). `current` is the
    /// hash of what is on disk now, `None` when the file does not exist.
    #[error("{} changed since it was read", path.display())]
    Conflict {
        path: PathBuf,
        current: Option<String>,
    },
    /// The content does not validate: nothing was written.
    #[error("{} is not valid ({} problem(s))", path.display(), diagnostics.len())]
    Invalid {
        path: PathBuf,
        diagnostics: Vec<Located>,
    },
    #[error("{} already exists", .0.display())]
    Exists(PathBuf),
    #[error("{} does not exist", .0.display())]
    NotFound(PathBuf),
    /// A name that cannot be a file name (`a-z A-Z 0-9 . _ -`, not starting with `.` or `-`).
    #[error("invalid name {0:?}")]
    InvalidName(String),
    #[error("unknown template {0:?}")]
    UnknownTemplate(String),
    /// A learned permission to revoke is not there.
    #[error("no learned permission {0:?}")]
    UnknownRule(String),
    /// Deleting the project's files would delete one of its repositories.
    #[error("repository {} is inside the project folder", .0.display())]
    RepoInsideHome(PathBuf),
    #[error("cannot write {}: {source}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

impl WriteError {
    fn io(path: &Path) -> impl FnOnce(std::io::Error) -> Self + '_ {
        move |source| Self::Io {
            path: path.to_path_buf(),
            source,
        }
    }
}

/// A file as read: its text and the hash a later write must give back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileText {
    pub text: String,
    pub hash: String,
}

/// A successful write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    pub path: PathBuf,
    /// Hash of the new content (the `expected` of the next write).
    pub hash: String,
    /// Warnings of the validation (errors refuse the write).
    pub warnings: Vec<Located>,
}

// ---------------------------------------------------------------------------
// Files
// ---------------------------------------------------------------------------

/// Hash of a file's content (SHA-256, lowercase hex).
pub fn content_hash(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Reads a text file; `None` when it does not exist.
pub fn read_text(path: &Path) -> Result<Option<FileText>, WriteError> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(FileText {
            hash: content_hash(&text),
            text,
        })),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(WriteError::io(path)(e)),
    }
}

/// Checks that `path` is still what the client read: `expected` is the hash it read, `None`
/// meaning "the file must not exist". Returns what is on disk.
pub fn check_unchanged(
    path: &Path,
    expected: Option<&str>,
) -> Result<Option<FileText>, WriteError> {
    let current = read_text(path)?;
    let matches = match (&current, expected) {
        (None, None) => true,
        (Some(file), Some(hash)) => file.hash == hash,
        _ => false,
    };
    if matches {
        Ok(current)
    } else {
        Err(WriteError::Conflict {
            path: path.to_path_buf(),
            current: current.map(|f| f.hash),
        })
    }
}

/// Writes `text` to `path` atomically: a temporary file in the same folder, flushed, then
/// renamed over the target (parent folders are created).
pub fn write_atomic(path: &Path, text: &str) -> Result<(), WriteError> {
    let dir = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir).map_err(WriteError::io(dir))?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let tmp = dir.join(format!(".{name}.{}-{nanos}.tmp", std::process::id()));
    let written = (|| {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()
    })();
    if let Err(e) = written {
        let _ = fs::remove_file(&tmp);
        return Err(WriteError::io(&tmp)(e));
    }
    // A sync client or an antivirus may hold the target for a moment: retry the rename.
    let mut attempt = 0;
    loop {
        match fs::rename(&tmp, path) {
            Ok(()) => return Ok(()),
            Err(e) if attempt < 5 && e.kind() == std::io::ErrorKind::PermissionDenied => {
                attempt += 1;
                std::thread::sleep(Duration::from_millis(40 * attempt));
            }
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                return Err(WriteError::io(path)(e));
            }
        }
    }
}

/// Deletes a file after checking it is still what the client read (`expected`, when given).
pub fn remove_file(path: &Path, expected: Option<&str>) -> Result<(), WriteError> {
    let Some(current) = read_text(path)? else {
        return Err(WriteError::NotFound(path.to_path_buf()));
    };
    if let Some(hash) = expected
        && current.hash != hash
    {
        return Err(WriteError::Conflict {
            path: path.to_path_buf(),
            current: Some(current.hash),
        });
    }
    fs::remove_file(path).map_err(WriteError::io(path))
}

/// A name usable as a file or folder name on every platform: `a-z A-Z 0-9 . _ -`, at most 64
/// characters, not starting with `.` or `-`.
pub fn is_valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with(['.', '-'])
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        && !name.ends_with('.')
}

/// A folder name made from a display name: `"My App 2"` → `"my-app-2"`.
pub fn slugify(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        let c = match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c => c,
        };
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out.truncate(64);
    out
}

/// Writes the published JSON schemas to `<root>/schemas/` when they are missing or out of date,
/// so the header of the files the app creates points to something.
pub fn ensure_schemas(root: &Path) -> Result<(), WriteError> {
    let dir = root.join(SCHEMAS_DIR);
    for (name, schema) in crate::schema::all() {
        let path = dir.join(name);
        let text = crate::schema::render(&schema);
        if read_text(&path)?.is_none_or(|f| f.text != text) {
            write_atomic(&path, &text)?;
        }
    }
    Ok(())
}

/// The header line for a new file at `path`: a relative link to `<root>/schemas/<kind>`.
pub fn schema_header(root: &Path, path: &Path, kind: FileKind) -> String {
    let depth = path
        .parent()
        .and_then(|dir| dir.strip_prefix(root).ok())
        .map_or(0, |rel| rel.components().count());
    format!(
        "{SCHEMA_HEADER}{}{SCHEMAS_DIR}/{}",
        "../".repeat(depth),
        kind.schema_file()
    )
}

/// Puts `header` on top of `text`: replaces a relative schema header (it points to the
/// managed `schemas/` folder from another depth), keeps an absolute one, adds one when missing.
pub fn with_header(text: &str, header: &str) -> String {
    let mut lines = text.split_inclusive('\n');
    let first = text.lines().next().unwrap_or("");
    if let Some(target) = first.strip_prefix(SCHEMA_HEADER) {
        let absolute = target.contains("://") || Path::new(target.trim()).is_absolute();
        if absolute {
            return text.to_owned();
        }
        lines.next();
        let rest: String = lines.collect();
        return format!("{header}\n{rest}");
    }
    format!("{header}\n{text}")
}

// ---------------------------------------------------------------------------
// Parsing and validation
// ---------------------------------------------------------------------------

/// Parses YAML text into `T`; a failure is one error diagnostic with its line and column.
pub fn parse_text<T: DeserializeOwned>(path: &Path, text: &str) -> Result<T, Located> {
    serde_yaml_ng::from_str(text).map_err(|e| {
        let location = e.location();
        Located {
            diagnostic: Diagnostic::error(path, "config.diag.read_error").arg("detail", &e),
            line: location.as_ref().map(serde_yaml_ng::Location::line),
            column: location.as_ref().map(serde_yaml_ng::Location::column),
        }
    })
}

/// A file about to be written, to check against the catalog.
#[derive(Debug, Clone)]
pub enum Candidate {
    Agent(AgentDef),
    Orchestration(Orchestration),
    Project(ProjectConfig),
}

/// Validates `candidate`, to be written at `path` (inside `project`, or at the root level),
/// against `base` with the candidate in place. Returns the diagnostics about `path` only,
/// positioned in `text` when it is given.
pub fn check_candidate(
    base: &Catalog,
    project: Option<&str>,
    path: &Path,
    candidate: &Candidate,
    text: Option<&str>,
) -> Vec<Located> {
    let mut catalog = base.clone();
    catalog.diagnostics.clear();
    let mut extra = Vec::new();
    match candidate {
        Candidate::Agent(def) => {
            let file = ConfigFile {
                path: path.to_path_buf(),
                value: def.clone(),
            };
            let map = match project.and_then(|p| catalog.projects.get_mut(p)) {
                Some(entry) => &mut entry.agents,
                None => &mut catalog.agents,
            };
            map.retain(|_, f| f.path != path);
            map.insert(def.name.clone(), file);
        }
        Candidate::Orchestration(orch) => {
            let file = ConfigFile {
                path: path.to_path_buf(),
                value: orch.clone(),
            };
            let map = match project.and_then(|p| catalog.projects.get_mut(p)) {
                Some(entry) => &mut entry.orchestrations,
                None => &mut catalog.orchestrations,
            };
            map.retain(|_, f| f.path != path);
            map.insert(orch.name.clone(), file);
        }
        Candidate::Project(config) => {
            let key = project.unwrap_or_default().to_owned();
            let file = ConfigFile {
                path: path.to_path_buf(),
                value: config.clone(),
            };
            match catalog.projects.get_mut(&key) {
                Some(entry) => entry.config = file,
                None => {
                    catalog.projects.insert(
                        key.clone(),
                        ProjectEntry {
                            home_dir: path.parent().unwrap_or(path).to_path_buf(),
                            config: file,
                            agents: Default::default(),
                            orchestrations: Default::default(),
                            skills: Default::default(),
                        },
                    );
                }
            }
            extra = project_checks(&catalog, &key, path, config);
        }
    }
    validate(&mut catalog);
    catalog
        .diagnostics
        .into_iter()
        .chain(extra)
        .filter(|d| d.path == path)
        .map(|d| locate(d, text))
        .collect()
}

/// Checks of `project.yaml` that [`validate`] does not make (it trusts the loader for them).
fn project_checks(
    catalog: &Catalog,
    key: &str,
    path: &Path,
    config: &ProjectConfig,
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    if config.name.trim().is_empty() {
        out.push(Diagnostic::error(path, "config.diag.empty_field").arg("field", "name"));
    }
    if config.max_agents == Some(0) {
        out.push(Diagnostic::error(path, "config.diag.max_agents_zero"));
    }
    let mut seen = std::collections::BTreeSet::new();
    for repo in &config.repos {
        if repo.name.trim().is_empty() {
            out.push(Diagnostic::error(path, "config.diag.empty_field").arg("field", "repos.name"));
        } else if !seen.insert(repo.name.as_str()) {
            out.push(Diagnostic::error(path, "config.diag.duplicate_repo").arg("name", &repo.name));
        }
        if repo.path.trim().is_empty() {
            out.push(
                Diagnostic::error(path, "config.diag.empty_field")
                    .arg("field", format!("repos.{}.path", repo.name)),
            );
        }
    }
    let agents = catalog.agents_for(Some(key));
    for name in config.agents.keys() {
        if !agents.contains_key(name.as_str()) {
            out.push(
                Diagnostic::warning(path, "config.diag.project_override_unknown_agent")
                    .arg("name", name),
            );
        }
    }
    out
}

/// Positions a diagnostic in `text`. With a step (`id`): the line of the value it names inside
/// that step (`name`, `target`, `repo`, `from`), else the step's `id:` line. Without a step:
/// the first line that uses the value.
fn locate(diagnostic: Diagnostic, text: Option<&str>) -> Located {
    let mut located = Located::new(diagnostic);
    let Some(text) = text else {
        return located;
    };
    let arg = |name: &str| {
        located
            .diagnostic
            .args
            .iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| v.clone())
    };
    let values: Vec<String> = ["name", "target", "repo", "from"]
        .iter()
        .filter_map(|k| arg(k))
        .collect();
    let in_text = |text: &str| values.iter().find_map(|value| find_token(text, value));
    let position = match arg("id").and_then(|id| find_step(text, &id)) {
        Some((line, column)) => {
            let block = step_block(text, line, column);
            Some(in_text(&block).map_or((line, column), |(l, c)| (line + l - 1, c)))
        }
        None => in_text(text),
    };
    if let Some((line, column)) = position {
        located.line = Some(line);
        located.column = Some(column);
    }
    located
}

/// `(line, column)` of `id: <id>`, 1-based.
fn find_step(text: &str, id: &str) -> Option<(usize, usize)> {
    text.lines().enumerate().find_map(|(n, line)| {
        let trimmed = line.trim_start().trim_start_matches("- ");
        let rest = trimmed.strip_prefix("id:")?;
        let value = rest.trim().trim_matches(['"', '\'']);
        (value == id).then(|| (n + 1, line.len() - trimmed.len() + 1))
    })
}

/// The lines of the step whose `id:` sits at `line`/`column` (1-based): up to the next list
/// item or key at the same or a lower indentation.
fn step_block(text: &str, line: usize, column: usize) -> String {
    // The `- ` of the item is left of the `id:` column when `id` is the item's first key.
    let item_indent = column.saturating_sub(1);
    let mut lines = text.lines().skip(line - 1);
    let mut block: Vec<&str> = lines.next().into_iter().collect();
    for next in lines {
        let indent = next.len() - next.trim_start().len();
        let trimmed = next.trim_start();
        if !trimmed.is_empty() && !trimmed.starts_with('#') && indent < item_indent {
            break;
        }
        block.push(next);
    }
    block.join("\n")
}

/// `(line, column)` of the first use of `token` as a value (not in a comment, not the
/// document's own `name:`), 1-based.
fn find_token(text: &str, token: &str) -> Option<(usize, usize)> {
    if token.is_empty() {
        return None;
    }
    let is_word = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '.');
    text.lines().enumerate().find_map(|(n, line)| {
        let code = line.split(" #").next().unwrap_or(line);
        if code.trim_start().starts_with('#') || code.starts_with("name:") {
            return None;
        }
        let mut from = 0;
        while let Some(i) = code[from..].find(token) {
            let start = from + i;
            let end = start + token.len();
            let before = code[..start].chars().next_back();
            let after = code[end..].chars().next();
            if !before.is_some_and(is_word) && !after.is_some_and(is_word) {
                return Some((n + 1, code[..start].chars().count() + 1));
            }
            from = end;
        }
        None
    })
}

// ---------------------------------------------------------------------------
// Rendering (targeted patch of the top-level keys)
// ---------------------------------------------------------------------------

/// The YAML text of `value`. With `old` (the current file), only the top-level keys whose value
/// changed are rewritten: the others keep their text and comments. New files, and files the
/// patcher cannot read block by block, are fully serialized below their leading comment lines.
pub fn render_document<T>(old: Option<&str>, value: &T) -> Result<String, serde_yaml_ng::Error>
where
    T: Serialize + DeserializeOwned + PartialEq,
{
    let full = serde_yaml_ng::to_value(value)?;
    let pruned = drop_defaults(prune(full.clone()), value);
    let crlf = old.is_some_and(|o| o.contains("\r\n"));
    let text = old
        .and_then(|old| patch_top_level(old, &full, &pruned))
        .filter(|text| roundtrips(text, value))
        .map_or_else(
            || {
                let prefix = old.map(leading_comments).unwrap_or_default();
                let body = [&pruned, &full]
                    .into_iter()
                    .map(serde_yaml_ng::to_string)
                    .collect::<Result<Vec<_>, _>>()?
                    .into_iter()
                    .find(|body| roundtrips(body, value))
                    .unwrap_or(serde_yaml_ng::to_string(&full)?);
                Ok::<_, serde_yaml_ng::Error>(format!("{prefix}{body}"))
            },
            Ok,
        )?;
    Ok(if crlf {
        text.replace("\r\n", "\n").replace('\n', "\r\n")
    } else {
        text
    })
}

/// Drops the top-level keys whose value is the default (`user_settings: true`…): the value
/// reads back the same without them.
fn drop_defaults<T: DeserializeOwned + PartialEq>(value: Yaml, target: &T) -> Yaml {
    let Yaml::Mapping(mut map) = value else {
        return value;
    };
    let keys: Vec<Yaml> = map.keys().cloned().collect();
    for key in keys {
        let mut without = map.clone();
        without.remove(&key);
        if serde_yaml_ng::from_value::<T>(Yaml::Mapping(without.clone()))
            .is_ok_and(|v| v == *target)
        {
            map = without;
        }
    }
    Yaml::Mapping(map)
}

fn roundtrips<T: DeserializeOwned + PartialEq>(text: &str, value: &T) -> bool {
    serde_yaml_ng::from_str::<T>(text).is_ok_and(|back| back == *value)
}

/// The comment and blank lines at the top of a file (the schema header among them).
fn leading_comments(text: &str) -> String {
    text.split_inclusive('\n')
        .take_while(|l| {
            let t = l.trim();
            t.is_empty() || t.starts_with('#')
        })
        .collect()
}

/// Drops the null values and empty collections of mappings (the defaults a person leaves out).
fn prune(value: Yaml) -> Yaml {
    match value {
        Yaml::Mapping(map) => Yaml::Mapping(
            map.into_iter()
                .filter_map(|(k, v)| {
                    let v = prune(v);
                    let empty = match &v {
                        Yaml::Null => true,
                        Yaml::Sequence(s) => s.is_empty(),
                        Yaml::Mapping(m) => m.is_empty(),
                        _ => false,
                    };
                    (!empty).then_some((k, v))
                })
                .collect(),
        ),
        Yaml::Sequence(items) => Yaml::Sequence(items.into_iter().map(prune).collect()),
        other => other,
    }
}

/// One top-level key of a file and its text (comment lines just above it included).
struct Block {
    key: String,
    text: String,
}

/// Splits a block-style YAML mapping into its top-level keys. `None` for anything else
/// (flow style, several documents, keys the splitter does not understand).
fn split_blocks(text: &str) -> Option<(String, Vec<Block>, String)> {
    let mut prefix = String::new();
    let mut blocks: Vec<Block> = Vec::new();
    let mut pending = String::new();
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end_matches(['\n', '\r']);
        let trimmed = bare.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            pending.push_str(line);
            continue;
        }
        if trimmed == "---" && blocks.is_empty() {
            pending.push_str(line);
            continue;
        }
        let top_level = !bare.starts_with([' ', '\t', '-']);
        if !top_level {
            let current = blocks.last_mut()?;
            current.text.push_str(&pending);
            current.text.push_str(line);
            pending.clear();
            continue;
        }
        let key = top_level_key(bare)?;
        if blocks.is_empty() {
            prefix = std::mem::take(&mut pending);
        }
        blocks.push(Block {
            key,
            text: format!("{}{line}", std::mem::take(&mut pending)),
        });
    }
    Some((prefix, blocks, pending))
}

/// `key` of a `key: ...` line at column 0 (plain keys only).
fn top_level_key(line: &str) -> Option<String> {
    let (key, rest) = line.split_once(':')?;
    let plain = !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'));
    (plain && (rest.is_empty() || rest.starts_with([' ', '\t']))).then(|| key.to_owned())
}

/// Rewrites the blocks of the keys whose value changed between `old` and `full`; renders
/// `pruned` for them, appends new keys, drops removed ones.
fn patch_top_level(old: &str, full: &Yaml, pruned: &Yaml) -> Option<String> {
    let Yaml::Mapping(old_map) = serde_yaml_ng::from_str::<Yaml>(old).ok()? else {
        return None;
    };
    let (Yaml::Mapping(full), Yaml::Mapping(pruned)) = (full, pruned) else {
        return None;
    };
    let (prefix, blocks, trailer) = split_blocks(old)?;
    if blocks.len() != old_map.len() {
        return None;
    }
    let mut out = prefix;
    for block in &blocks {
        let key = Yaml::String(block.key.clone());
        let old_value = old_map.get(&key)?;
        if full.get(&key) == Some(old_value) {
            out.push_str(&block.text);
            if !out.ends_with('\n') {
                out.push('\n');
            }
        } else if let Some(value) = pruned.get(&key) {
            // Comment lines above the key stay.
            let lead: String = block
                .text
                .split_inclusive('\n')
                .take_while(|l| {
                    let t = l.trim();
                    t.is_empty() || t.starts_with('#')
                })
                .collect();
            out.push_str(&lead);
            out.push_str(&render_entry(&key, value)?);
        }
    }
    for (key, value) in pruned {
        if !old_map.contains_key(key) {
            out.push_str(&render_entry(key, value)?);
        }
    }
    out.push_str(&trailer);
    Some(out)
}

fn render_entry(key: &Yaml, value: &Yaml) -> Option<String> {
    let mut one = Mapping::new();
    one.insert(key.clone(), value.clone());
    serde_yaml_ng::to_string(&one).ok()
}

// ---------------------------------------------------------------------------
// Learned permissions
// ---------------------------------------------------------------------------

/// The categories of a [`PermissionPolicy`], in the order of the spec.
pub const PERMISSION_CATEGORIES: [&str; 5] = [
    "edit_files",
    "run_commands",
    "network",
    "delete_files",
    "git_push",
];

/// The field of `policy` named `category` (see [`PERMISSION_CATEGORIES`]).
pub fn policy_field_mut<'a>(
    policy: &'a mut PermissionPolicy,
    category: &str,
) -> Option<&'a mut Option<PermissionRule>> {
    Some(match category {
        "edit_files" => &mut policy.edit_files,
        "run_commands" => &mut policy.run_commands,
        "network" => &mut policy.network,
        "delete_files" => &mut policy.delete_files,
        "git_push" => &mut policy.git_push,
        _ => return None,
    })
}

/// Removes a learned rule: the whole category, or one pattern of it. `false` when there was
/// nothing to remove.
pub fn revoke_rule(policy: &mut PermissionPolicy, category: &str, pattern: Option<&str>) -> bool {
    let Some(field) = policy_field_mut(policy, category) else {
        return false;
    };
    match (field.as_mut(), pattern) {
        (None, _) => false,
        (Some(_), None) => {
            *field = None;
            true
        }
        (Some(PermissionRule::Patterns(patterns)), Some(pattern)) => {
            let before = patterns.len();
            patterns.retain(|p| p != pattern);
            let removed = patterns.len() != before;
            if patterns.is_empty() {
                *field = None;
            }
            removed
        }
        (Some(PermissionRule::Mode(_)), Some(_)) => false,
    }
}

// ---------------------------------------------------------------------------
// The root folder writer
// ---------------------------------------------------------------------------

/// How a new agent is made.
#[derive(Debug, Clone)]
pub enum NewAgent {
    /// A structured definition (its `name` is the agent's name).
    Definition(Box<AgentDef>),
    /// One of [`templates::AGENT_TEMPLATES`].
    Template { template: String, name: String },
    /// A copy of another agent file, renamed (comments kept).
    Duplicate { from: PathBuf, name: String },
    /// The concierge (spec §17), from [`templates::concierge_agent`]: always named
    /// `concierge`, at the root level.
    Concierge {
        harness: honeypot_core::HarnessKind,
        model: Option<String>,
        effort: Option<crate::model::Effort>,
    },
}

/// How a new orchestration is made.
#[derive(Debug, Clone)]
pub enum NewOrchestration {
    /// YAML text, as typed (its `name` is the orchestration's name).
    Text(String),
    /// One of [`templates::ORCHESTRATION_TEMPLATES`]; `agent` fills its agent steps (default:
    /// the first agent visible from the scope).
    Template {
        template: String,
        name: String,
        agent: Option<String>,
    },
    /// A copy of another orchestration file, renamed (comments kept).
    Duplicate { from: PathBuf, name: String },
}

/// Writes the files of one root folder, checked against its current catalog.
///
/// The caller serializes writes (one writer at a time) and reloads the catalog after each one.
/// `project` arguments are the **location** of a file (`None` = root level), not a view.
pub struct RootWriter<'a> {
    pub root: &'a Path,
    pub catalog: &'a Catalog,
}

impl<'a> RootWriter<'a> {
    pub fn new(root: &'a Path, catalog: &'a Catalog) -> Self {
        Self { root, catalog }
    }

    // -- paths -----------------------------------------------------------------

    pub fn project_dir(&self, key: &str) -> PathBuf {
        self.root.join(PROJECTS_DIR).join(key)
    }

    pub fn project_file(&self, key: &str) -> PathBuf {
        self.project_dir(key).join(PROJECT_FILE)
    }

    pub fn prompt_file(&self, key: &str) -> PathBuf {
        self.project_dir(key).join(PROJECT_PROMPT_FILE)
    }

    fn scope_dir(&self, project: Option<&str>) -> PathBuf {
        project.map_or_else(|| self.root.to_path_buf(), |p| self.project_dir(p))
    }

    /// Where a new agent file goes.
    pub fn agent_path(&self, project: Option<&str>, name: &str) -> PathBuf {
        self.scope_dir(project)
            .join(AGENTS_DIR)
            .join(format!("{name}.yaml"))
    }

    /// Where a new orchestration file goes.
    pub fn orchestration_path(&self, project: Option<&str>, name: &str) -> PathBuf {
        self.scope_dir(project)
            .join(ORCHESTRATIONS_DIR)
            .join(format!("{name}.yaml"))
    }

    fn require_project(&self, project: Option<&str>) -> Result<(), WriteError> {
        match project {
            Some(p) if !self.catalog.projects.contains_key(p) => {
                Err(WriteError::NotFound(self.project_file(p)))
            }
            _ => Ok(()),
        }
    }

    /// Validates and writes; refuses on any error diagnostic.
    fn commit(
        &self,
        project: Option<&str>,
        path: &Path,
        candidate: &Candidate,
        text: &str,
    ) -> Result<Saved, WriteError> {
        let diagnostics = check_candidate(self.catalog, project, path, candidate, Some(text));
        if diagnostics.iter().any(Located::is_error) {
            return Err(WriteError::Invalid {
                path: path.to_path_buf(),
                diagnostics,
            });
        }
        write_atomic(path, text)?;
        Ok(Saved {
            path: path.to_path_buf(),
            hash: content_hash(text),
            warnings: diagnostics,
        })
    }

    fn header(&self, path: &Path, kind: FileKind) -> Result<String, WriteError> {
        ensure_schemas(self.root)?;
        Ok(schema_header(self.root, path, kind))
    }

    fn render<T>(&self, path: &Path, old: Option<&str>, value: &T) -> Result<String, WriteError>
    where
        T: Serialize + DeserializeOwned + PartialEq,
    {
        render_document(old, value).map_err(|e| WriteError::Invalid {
            path: path.to_path_buf(),
            diagnostics: vec![Located::new(
                Diagnostic::error(path, "config.diag.read_error").arg("detail", e),
            )],
        })
    }

    fn invalid(path: &Path, key: &'static str, args: &[(&'static str, &str)]) -> WriteError {
        let mut diagnostic = Diagnostic::error(path, key);
        for (k, v) in args {
            diagnostic = diagnostic.arg(k, v);
        }
        WriteError::Invalid {
            path: path.to_path_buf(),
            diagnostics: vec![Located::new(diagnostic)],
        }
    }

    // -- projects --------------------------------------------------------------

    /// Creates `projects/<key>/` with `project.yaml` and an empty `AGENTS.md`.
    pub fn create_project(&self, key: &str, config: &ProjectConfig) -> Result<Saved, WriteError> {
        if !is_valid_name(key) {
            return Err(WriteError::InvalidName(key.to_owned()));
        }
        let dir = self.project_dir(key);
        if dir.exists() {
            return Err(WriteError::Exists(dir));
        }
        let path = self.project_file(key);
        let header = self.header(&path, FileKind::Project)?;
        let body = self.render(&path, None, config)?;
        let text = format!("{header}\n{body}");
        let saved = self.commit(Some(key), &path, &Candidate::Project(config.clone()), &text)?;
        write_atomic(&self.prompt_file(key), "")?;
        Ok(saved)
    }

    /// Replaces the content of `project.yaml` (targeted patch, see the module documentation).
    pub fn update_project(
        &self,
        key: &str,
        expected: &str,
        config: &ProjectConfig,
    ) -> Result<Saved, WriteError> {
        let path = self.project_file(key);
        let current = check_unchanged(&path, Some(expected))?
            .ok_or_else(|| WriteError::NotFound(path.clone()))?;
        let text = self.render(&path, Some(&current.text), config)?;
        self.commit(Some(key), &path, &Candidate::Project(config.clone()), &text)
    }

    /// Replaces `project.yaml` with YAML text as typed (comments kept). Validated like
    /// [`Self::update_project`]; the schema header of the file is kept when the text has none.
    pub fn update_project_text(
        &self,
        key: &str,
        expected: &str,
        text: &str,
    ) -> Result<Saved, WriteError> {
        let path = self.project_file(key);
        let current = check_unchanged(&path, Some(expected))?
            .ok_or_else(|| WriteError::NotFound(path.clone()))?;
        let config: ProjectConfig = parse_text(&path, text).map_err(|d| WriteError::Invalid {
            path: path.clone(),
            diagnostics: vec![d],
        })?;
        let old_header = current
            .text
            .lines()
            .next()
            .filter(|l| l.starts_with(SCHEMA_HEADER));
        let text = match old_header {
            Some(header) if !text.starts_with(SCHEMA_HEADER) => format!("{header}\n{text}"),
            _ => text.to_owned(),
        };
        self.commit(Some(key), &path, &Candidate::Project(config), &text)
    }

    /// Writes the project's `AGENTS.md`; `expected` = `None` when it does not exist yet.
    pub fn write_prompt(
        &self,
        key: &str,
        expected: Option<&str>,
        text: &str,
    ) -> Result<Saved, WriteError> {
        self.require_project(Some(key))?;
        let path = self.prompt_file(key);
        check_unchanged(&path, expected)?;
        write_atomic(&path, text)?;
        Ok(Saved {
            hash: content_hash(text),
            path,
            warnings: Vec::new(),
        })
    }

    /// Deletes the project's home folder (`projects/<key>/`). Refused when a repository of the
    /// project sits inside it: the user's repositories are never touched.
    pub fn delete_project_files(&self, key: &str) -> Result<PathBuf, WriteError> {
        if !is_valid_name(key) {
            return Err(WriteError::InvalidName(key.to_owned()));
        }
        let dir = self.project_dir(key);
        if !dir.is_dir() {
            return Err(WriteError::NotFound(dir));
        }
        let home = dir.canonicalize().map_err(WriteError::io(&dir))?;
        if let Some(entry) = self.catalog.projects.get(key) {
            for repo in &entry.config.value.repos {
                let path = Path::new(&repo.path);
                let path = if path.is_absolute() {
                    path.to_path_buf()
                } else {
                    dir.join(path)
                };
                if path.canonicalize().is_ok_and(|p| p.starts_with(&home)) {
                    return Err(WriteError::RepoInsideHome(path));
                }
            }
        }
        fs::remove_dir_all(&dir).map_err(WriteError::io(&dir))?;
        Ok(dir)
    }

    /// Adds a learned rule to the project's `learned_permissions` (spec §5).
    pub fn learn_for_project(
        &self,
        key: &str,
        rule: &PermissionPolicy,
    ) -> Result<Saved, WriteError> {
        let path = self.project_file(key);
        let current = read_text(&path)?.ok_or_else(|| WriteError::NotFound(path.clone()))?;
        let mut config: ProjectConfig =
            parse_text(&path, &current.text).map_err(|d| WriteError::Invalid {
                path: path.clone(),
                diagnostics: vec![d],
            })?;
        config.learned_permissions = config.learned_permissions.with_learned(rule);
        let text = self.render(&path, Some(&current.text), &config)?;
        self.commit(Some(key), &path, &Candidate::Project(config), &text)
    }

    /// Adds a learned rule to the `learned_permissions` of the agent file at `path`.
    pub fn learn_for_agent(
        &self,
        project: Option<&str>,
        path: &Path,
        rule: &PermissionPolicy,
    ) -> Result<Saved, WriteError> {
        self.edit_agent_file(project, path, None, |def| {
            def.learned_permissions = def.learned_permissions.with_learned(rule);
            true
        })
    }

    /// Revokes a learned rule of the project: a whole category, or one pattern of it.
    pub fn revoke_for_project(
        &self,
        key: &str,
        category: &str,
        pattern: Option<&str>,
    ) -> Result<Saved, WriteError> {
        let path = self.project_file(key);
        let current = read_text(&path)?.ok_or_else(|| WriteError::NotFound(path.clone()))?;
        let mut config: ProjectConfig =
            parse_text(&path, &current.text).map_err(|d| WriteError::Invalid {
                path: path.clone(),
                diagnostics: vec![d],
            })?;
        if !revoke_rule(&mut config.learned_permissions, category, pattern) {
            return Err(WriteError::UnknownRule(category.to_owned()));
        }
        let text = self.render(&path, Some(&current.text), &config)?;
        self.commit(Some(key), &path, &Candidate::Project(config), &text)
    }

    /// Revokes a learned rule of the agent file at `path`.
    pub fn revoke_for_agent(
        &self,
        project: Option<&str>,
        path: &Path,
        category: &str,
        pattern: Option<&str>,
    ) -> Result<Saved, WriteError> {
        self.edit_agent_file(project, path, None, |def| {
            revoke_rule(&mut def.learned_permissions, category, pattern)
        })
        .map_err(|e| match e {
            WriteError::UnknownRule(_) => WriteError::UnknownRule(category.to_owned()),
            other => other,
        })
    }

    fn edit_agent_file(
        &self,
        project: Option<&str>,
        path: &Path,
        expected: Option<&str>,
        edit: impl FnOnce(&mut AgentDef) -> bool,
    ) -> Result<Saved, WriteError> {
        let current = read_text(path)?.ok_or_else(|| WriteError::NotFound(path.to_path_buf()))?;
        if let Some(hash) = expected
            && current.hash != hash
        {
            return Err(WriteError::Conflict {
                path: path.to_path_buf(),
                current: Some(current.hash),
            });
        }
        let mut def: AgentDef =
            parse_text(path, &current.text).map_err(|d| WriteError::Invalid {
                path: path.to_path_buf(),
                diagnostics: vec![d],
            })?;
        if !edit(&mut def) {
            return Err(WriteError::UnknownRule(String::new()));
        }
        let text = self.render(path, Some(&current.text), &def)?;
        self.commit(project, path, &Candidate::Agent(def), &text)
    }

    // -- agents ----------------------------------------------------------------

    /// Creates an agent file in `project` (or at the root level).
    pub fn create_agent(&self, project: Option<&str>, new: NewAgent) -> Result<Saved, WriteError> {
        self.require_project(project)?;
        let (name, def, text) = match new {
            NewAgent::Definition(def) => {
                let def = *def;
                let path = self.agent_path(project, &def.name);
                let body = self.render(&path, None, &def)?;
                (def.name.clone(), Some(def), body)
            }
            NewAgent::Template { template, name } => {
                let text = templates::agent(&template, &name)
                    .ok_or_else(|| WriteError::UnknownTemplate(template.clone()))?;
                (name, None, text)
            }
            NewAgent::Concierge {
                harness,
                model,
                effort,
            } => (
                honeypot_core::concierge::CONCIERGE_AGENT.to_owned(),
                None,
                templates::concierge_agent(harness, model.as_deref(), effort),
            ),
            NewAgent::Duplicate { from, name } => {
                let source = read_text(&from)?.ok_or_else(|| WriteError::NotFound(from.clone()))?;
                let mut def: AgentDef =
                    parse_text(&from, &source.text).map_err(|d| WriteError::Invalid {
                        path: from.clone(),
                        diagnostics: vec![d],
                    })?;
                def.name = name.clone();
                let text = self.render(&from, Some(&source.text), &def)?;
                (name, Some(def), text)
            }
        };
        if !is_valid_name(&name) {
            return Err(WriteError::InvalidName(name));
        }
        let path = self.agent_path(project, &name);
        self.check_new_name(project, &path, &name, FileKind::Agent)?;
        let text = with_header(&text, &self.header(&path, FileKind::Agent)?);
        let def = match def {
            Some(def) => def,
            None => parse_text(&path, &text).map_err(|d| WriteError::Invalid {
                path: path.clone(),
                diagnostics: vec![d],
            })?,
        };
        self.commit(project, &path, &Candidate::Agent(def), &text)
    }

    /// Replaces an agent definition (targeted patch). The name cannot change: duplicate, then
    /// delete, to rename.
    pub fn update_agent(
        &self,
        project: Option<&str>,
        path: &Path,
        expected: &str,
        def: &AgentDef,
    ) -> Result<Saved, WriteError> {
        let current = check_unchanged(path, Some(expected))?
            .ok_or_else(|| WriteError::NotFound(path.to_path_buf()))?;
        let old_name = serde_yaml_ng::from_str::<AgentDef>(&current.text)
            .ok()
            .map(|d| d.name);
        if old_name.as_deref().is_some_and(|old| old != def.name) {
            return Err(Self::invalid(
                path,
                "config.diag.name_change",
                &[("name", &def.name)],
            ));
        }
        let text = self.render(path, Some(&current.text), def)?;
        self.commit(project, path, &Candidate::Agent(def.clone()), &text)
    }

    // -- orchestrations ----------------------------------------------------------

    /// Creates an orchestration file in `project` (or at the root level).
    pub fn create_orchestration(
        &self,
        project: Option<&str>,
        new: NewOrchestration,
    ) -> Result<Saved, WriteError> {
        self.require_project(project)?;
        let (name, text) = match new {
            NewOrchestration::Text(text) => {
                let probe = self.orchestration_path(project, "new");
                let orch: Orchestration =
                    parse_text(&probe, &text).map_err(|d| WriteError::Invalid {
                        path: probe.clone(),
                        diagnostics: vec![d],
                    })?;
                (orch.name, text)
            }
            NewOrchestration::Template {
                template,
                name,
                agent,
            } => {
                let agent = agent.or_else(|| {
                    self.catalog
                        .agents_for(project)
                        .keys()
                        .next()
                        .map(|k| (*k).to_owned())
                });
                let text = templates::orchestration(&template, &name, agent.as_deref())
                    .ok_or_else(|| WriteError::UnknownTemplate(template.clone()))?;
                (name, text)
            }
            NewOrchestration::Duplicate { from, name } => {
                let source = read_text(&from)?.ok_or_else(|| WriteError::NotFound(from.clone()))?;
                let mut orch: Orchestration =
                    parse_text(&from, &source.text).map_err(|d| WriteError::Invalid {
                        path: from.clone(),
                        diagnostics: vec![d],
                    })?;
                orch.name = name.clone();
                let text = self.render(&from, Some(&source.text), &orch)?;
                (name, text)
            }
        };
        if !is_valid_name(&name) {
            return Err(WriteError::InvalidName(name));
        }
        let path = self.orchestration_path(project, &name);
        self.check_new_name(project, &path, &name, FileKind::Orchestration)?;
        let text = with_header(&text, &self.header(&path, FileKind::Orchestration)?);
        let orch = parse_text(&path, &text).map_err(|d| WriteError::Invalid {
            path: path.clone(),
            diagnostics: vec![d],
        })?;
        self.commit(project, &path, &Candidate::Orchestration(orch), &text)
    }

    /// Diagnostics of an orchestration's YAML text, without writing anything. `path` is the
    /// file being edited, `None` for a new one.
    pub fn check_orchestration_text(
        &self,
        project: Option<&str>,
        path: Option<&Path>,
        text: &str,
    ) -> Vec<Located> {
        let probe = path.map_or_else(
            || self.orchestration_path(project, "new"),
            Path::to_path_buf,
        );
        let orch: Orchestration = match parse_text(&probe, text) {
            Ok(orch) => orch,
            Err(d) => return vec![d],
        };
        let path = path.map_or_else(
            || self.orchestration_path(project, &orch.name),
            Path::to_path_buf,
        );
        let mut out = Vec::new();
        if let Some(problem) =
            self.name_problem(project, &path, &orch.name, FileKind::Orchestration)
        {
            out.push(locate(problem, Some(text)));
        }
        out.extend(check_candidate(
            self.catalog,
            project,
            &path,
            &Candidate::Orchestration(orch),
            Some(text),
        ));
        out
    }

    /// Replaces an orchestration with YAML text as typed (comments kept). The schema header of
    /// the file is kept when the text has none.
    pub fn update_orchestration(
        &self,
        project: Option<&str>,
        path: &Path,
        expected: &str,
        text: &str,
    ) -> Result<Saved, WriteError> {
        let current = check_unchanged(path, Some(expected))?
            .ok_or_else(|| WriteError::NotFound(path.to_path_buf()))?;
        let orch: Orchestration = parse_text(path, text).map_err(|d| WriteError::Invalid {
            path: path.to_path_buf(),
            diagnostics: vec![d],
        })?;
        if let Some(problem) = self.name_problem(project, path, &orch.name, FileKind::Orchestration)
        {
            return Err(WriteError::Invalid {
                path: path.to_path_buf(),
                diagnostics: vec![locate(problem, Some(text))],
            });
        }
        let old_header = current
            .text
            .lines()
            .next()
            .filter(|l| l.starts_with(SCHEMA_HEADER));
        let text = match old_header {
            Some(header) if !text.starts_with(SCHEMA_HEADER) => format!("{header}\n{text}"),
            _ => text.to_owned(),
        };
        self.commit(project, path, &Candidate::Orchestration(orch), &text)
    }

    /// The new name must be a free file and a free name in its scope.
    fn check_new_name(
        &self,
        project: Option<&str>,
        path: &Path,
        name: &str,
        kind: FileKind,
    ) -> Result<(), WriteError> {
        if path.exists() {
            return Err(WriteError::Exists(path.to_path_buf()));
        }
        match self.name_problem(project, path, name, kind) {
            Some(_) => Err(WriteError::Exists(path.to_path_buf())),
            None => Ok(()),
        }
    }

    /// A file of the same scope, other than `path`, already defines `name`.
    fn name_problem(
        &self,
        project: Option<&str>,
        path: &Path,
        name: &str,
        kind: FileKind,
    ) -> Option<Diagnostic> {
        let other = match (kind, project.and_then(|p| self.catalog.projects.get(p))) {
            (FileKind::Agent, Some(entry)) => entry.agents.get(name).map(|f| &f.path),
            (FileKind::Agent, None) => self.catalog.agents.get(name).map(|f| &f.path),
            (FileKind::Orchestration, Some(entry)) => {
                entry.orchestrations.get(name).map(|f| &f.path)
            }
            (FileKind::Orchestration, None) => {
                self.catalog.orchestrations.get(name).map(|f| &f.path)
            }
            (FileKind::Project, _) => None,
        }?;
        (other != path).then(|| {
            Diagnostic::error(path, "config.diag.name_taken")
                .arg("name", name)
                .arg("other", other.display())
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::loader::load_root;
    use crate::model::{PermissionMode, RepoConfig};

    fn catalog(root: &Path) -> Catalog {
        let mut c = load_root(root);
        validate(&mut c);
        c
    }

    fn root_with_agent() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        let agents = tmp.path().join("agents");
        fs::create_dir_all(&agents).unwrap();
        fs::write(
            agents.join("dev.yaml"),
            "# yaml-language-server: $schema=../schemas/agent.schema.json\n\
             # The developer.\n\
             name: dev\n\
             harness: claude\n\
             # Fast model.\n\
             model: sonnet\n",
        )
        .unwrap();
        fs::create_dir_all(tmp.path().join("orchestrations")).unwrap();
        tmp
    }

    #[test]
    fn atomic_write_replaces_and_leaves_no_temp_file() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("a/b.yaml");
        write_atomic(&path, "one").unwrap();
        write_atomic(&path, "two").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "two");
        let names: Vec<_> = fs::read_dir(path.parent().unwrap()).unwrap().collect();
        assert_eq!(names.len(), 1, "no temporary file left");
    }

    #[test]
    fn a_changed_file_is_a_conflict() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("x.yaml");
        assert!(check_unchanged(&path, None).unwrap().is_none());
        fs::write(&path, "a: 1\n").unwrap();
        let hash = content_hash("a: 1\n");
        assert!(check_unchanged(&path, Some(&hash)).is_ok());
        fs::write(&path, "a: 2\n").unwrap();
        let err = check_unchanged(&path, Some(&hash)).unwrap_err();
        assert!(
            matches!(err, WriteError::Conflict { current: Some(h), .. } if h == content_hash("a: 2\n"))
        );
        assert!(matches!(
            check_unchanged(&path, None),
            Err(WriteError::Conflict { .. })
        ));
    }

    #[test]
    fn targeted_patch_keeps_comments_of_unchanged_keys() {
        let old = "# yaml-language-server: $schema=x\n# The developer.\nname: dev\nharness: claude\n# Fast model.\nmodel: sonnet\n";
        let mut def: AgentDef = serde_yaml_ng::from_str(old).unwrap();
        def.model = Some("opus".into());
        def.instructions = Some("line one\nline two\n".into());
        let text = render_document(Some(old), &def).unwrap();
        assert!(
            text.starts_with("# yaml-language-server: $schema=x\n# The developer.\nname: dev\n")
        );
        assert!(text.contains("# Fast model.\nmodel: opus\n"), "{text}");
        assert!(!text.contains("null"), "defaults stay out: {text}");
        assert!(!text.contains("user_settings"), "{text}");
        assert_eq!(serde_yaml_ng::from_str::<AgentDef>(&text).unwrap(), def);
    }

    #[test]
    fn removed_keys_disappear_and_crlf_is_kept() {
        let old = "name: dev\r\nharness: claude\r\nmodel: sonnet\r\n";
        let mut def: AgentDef = serde_yaml_ng::from_str(old).unwrap();
        def.model = None;
        let text = render_document(Some(old), &def).unwrap();
        assert_eq!(text, "name: dev\r\nharness: claude\r\n");
    }

    #[test]
    fn flow_style_falls_back_to_a_full_rewrite() {
        let old = "# head\n{name: dev, harness: claude}\n";
        let mut def: AgentDef = serde_yaml_ng::from_str(old).unwrap();
        def.model = Some("opus".into());
        let text = render_document(Some(old), &def).unwrap();
        assert!(text.starts_with("# head\n"));
        assert_eq!(serde_yaml_ng::from_str::<AgentDef>(&text).unwrap(), def);
    }

    #[test]
    fn header_is_relative_to_the_file() {
        let root = Path::new("/r");
        assert_eq!(
            schema_header(root, &root.join("agents/a.yaml"), FileKind::Agent),
            "# yaml-language-server: $schema=../schemas/agent.schema.json"
        );
        assert_eq!(
            schema_header(
                root,
                &root.join("projects/p/agents/a.yaml"),
                FileKind::Agent
            ),
            "# yaml-language-server: $schema=../../../schemas/agent.schema.json"
        );
        let moved = with_header(
            "# yaml-language-server: $schema=../schemas/agent.schema.json\nname: a\n",
            "# yaml-language-server: $schema=../../../schemas/agent.schema.json",
        );
        assert_eq!(
            moved,
            "# yaml-language-server: $schema=../../../schemas/agent.schema.json\nname: a\n"
        );
        assert!(with_header("name: a\n", "# h").starts_with("# h\nname: a"));
    }

    #[test]
    fn create_project_writes_config_prompt_and_schemas() {
        let tmp = root_with_agent();
        let c = catalog(tmp.path());
        let writer = RootWriter::new(tmp.path(), &c);
        let config = ProjectConfig {
            name: "My app".into(),
            repos: vec![RepoConfig {
                name: "app".into(),
                path: "C:/code/app".into(),
                setup: Some("npm install".into()),
                checks: [("test".to_owned(), "npm test".to_owned())].into(),
            }],
            max_agents: Some(3),
            permissions: Default::default(),
            agents: Default::default(),
            learned_permissions: Default::default(),
            ..Default::default()
        };
        let saved = writer.create_project("my-app", &config).unwrap();
        let text = fs::read_to_string(&saved.path).unwrap();
        assert!(
            text.starts_with("# yaml-language-server: $schema=../../schemas/project.schema.json\n")
        );
        assert_eq!(saved.hash, content_hash(&text));
        assert_eq!(
            parse_text::<ProjectConfig>(&saved.path, &text).unwrap(),
            config
        );
        assert_eq!(
            fs::read_to_string(writer.prompt_file("my-app")).unwrap(),
            ""
        );
        assert!(tmp.path().join("schemas/project.schema.json").is_file());
        assert!(matches!(
            writer.create_project("my-app", &config),
            Err(WriteError::Exists(_))
        ));
        assert!(matches!(
            writer.create_project("../x", &config),
            Err(WriteError::InvalidName(_))
        ));
    }

    #[test]
    fn project_text_is_written_as_typed_and_validated() {
        let tmp = root_with_agent();
        let c = catalog(tmp.path());
        let writer = RootWriter::new(tmp.path(), &c);
        let config = ProjectConfig {
            name: "App".into(),
            repos: vec![],
            max_agents: None,
            permissions: Default::default(),
            agents: Default::default(),
            learned_permissions: Default::default(),
            ..Default::default()
        };
        let saved = writer.create_project("app", &config).unwrap();
        let typed = "# Our app.\nname: App renamed\nmax_agents: 2\n";
        let Err(WriteError::Conflict { .. }) = writer.update_project_text("app", "stale", typed)
        else {
            panic!("conflict expected");
        };
        let bad = writer.update_project_text("app", &saved.hash, "name: [x\n");
        let Err(WriteError::Invalid { diagnostics, .. }) = bad else {
            panic!("invalid expected");
        };
        assert!(diagnostics[0].line.is_some(), "{diagnostics:?}");
        let zero = writer.update_project_text("app", &saved.hash, "name: A\nmax_agents: 0\n");
        assert!(matches!(zero, Err(WriteError::Invalid { .. })));
        let done = writer
            .update_project_text("app", &saved.hash, typed)
            .unwrap();
        let text = fs::read_to_string(&done.path).unwrap();
        assert!(
            text.starts_with("# yaml-language-server: $schema="),
            "{text}"
        );
        assert!(text.ends_with(typed), "comments kept: {text}");
        assert_eq!(done.hash, content_hash(&text));
    }

    #[test]
    fn invalid_project_is_refused_with_diagnostics() {
        let tmp = root_with_agent();
        let c = catalog(tmp.path());
        let writer = RootWriter::new(tmp.path(), &c);
        let repo = RepoConfig {
            name: "app".into(),
            path: "/x".into(),
            setup: None,
            checks: Default::default(),
        };
        let config = ProjectConfig {
            name: " ".into(),
            repos: vec![repo.clone(), repo],
            max_agents: Some(0),
            permissions: Default::default(),
            agents: Default::default(),
            learned_permissions: Default::default(),
            ..Default::default()
        };
        let Err(WriteError::Invalid { diagnostics, .. }) = writer.create_project("p", &config)
        else {
            panic!("refused expected");
        };
        let keys: Vec<_> = diagnostics.iter().map(|d| d.diagnostic.key).collect();
        assert!(keys.contains(&"config.diag.empty_field"), "{keys:?}");
        assert!(keys.contains(&"config.diag.duplicate_repo"), "{keys:?}");
        assert!(keys.contains(&"config.diag.max_agents_zero"), "{keys:?}");
        assert!(!tmp.path().join("projects/p").exists(), "nothing written");
    }

    #[test]
    fn orchestration_text_diagnostics_have_positions() {
        let tmp = root_with_agent();
        let c = catalog(tmp.path());
        let writer = RootWriter::new(tmp.path(), &c);
        let syntax = writer.check_orchestration_text(
            None,
            None,
            "name: x\nsteps:\n  - id: a\n    type: nope\n",
        );
        assert_eq!(syntax.len(), 1);
        assert!(syntax[0].line.is_some(), "{syntax:?}");

        let text = "name: flow\nsteps:\n  - id: first\n    type: agent\n    agent: dev\n  - id: second\n    type: agent\n    agent: ghost\n";
        let diags = writer.check_orchestration_text(None, None, text);
        let ghost = diags
            .iter()
            .find(|d| d.diagnostic.key == "config.diag.unknown_agent")
            .unwrap();
        // The `agent: ghost` line of step `second`, not the `id:` line.
        assert_eq!((ghost.line, ghost.column), (Some(8), Some(12)));
        let saved = writer.create_orchestration(None, NewOrchestration::Text(text.into()));
        assert!(matches!(saved, Err(WriteError::Invalid { .. })));
    }

    #[test]
    fn orchestration_from_template_and_duplicate() {
        let tmp = root_with_agent();
        let c = catalog(tmp.path());
        let writer = RootWriter::new(tmp.path(), &c);
        for template in templates::ORCHESTRATION_TEMPLATES {
            let name = format!("from-{template}");
            let saved = writer
                .create_orchestration(
                    None,
                    NewOrchestration::Template {
                        template: (*template).into(),
                        name: name.clone(),
                        agent: None,
                    },
                )
                .unwrap_or_else(|e| panic!("{template}: {e:?}"));
            assert!(saved.path.ends_with(format!("orchestrations/{name}.yaml")));
        }
        let c = catalog(tmp.path());
        let writer = RootWriter::new(tmp.path(), &c);
        let from = tmp.path().join("orchestrations/from-single-agent.yaml");
        let copy = writer
            .create_orchestration(
                None,
                NewOrchestration::Duplicate {
                    from,
                    name: "copy".into(),
                },
            )
            .unwrap();
        let text = fs::read_to_string(copy.path).unwrap();
        assert!(text.contains("name: copy"), "{text}");
        assert!(text.starts_with(SCHEMA_HEADER));
    }

    #[test]
    fn agent_crud_and_learned_permissions() {
        let tmp = root_with_agent();
        let c = catalog(tmp.path());
        let writer = RootWriter::new(tmp.path(), &c);
        let from = tmp.path().join("agents/dev.yaml");
        let saved = writer
            .create_agent(
                None,
                NewAgent::Duplicate {
                    from: from.clone(),
                    name: "dev2".into(),
                },
            )
            .unwrap();
        let text = fs::read_to_string(&saved.path).unwrap();
        assert!(text.contains("# Fast model.\nmodel: sonnet"), "{text}");
        assert!(matches!(
            writer.create_agent(
                None,
                NewAgent::Template {
                    template: "developer".into(),
                    name: "dev".into()
                }
            ),
            Err(WriteError::Exists(_))
        ));

        // Update with a stale hash, then with the right one.
        let mut def: AgentDef = parse_text(&from, &fs::read_to_string(&from).unwrap()).unwrap();
        def.model = Some("opus".into());
        assert!(matches!(
            writer.update_agent(None, &from, "stale", &def),
            Err(WriteError::Conflict { .. })
        ));
        let hash = content_hash(&fs::read_to_string(&from).unwrap());
        writer.update_agent(None, &from, &hash, &def).unwrap();
        let text = fs::read_to_string(&from).unwrap();
        assert!(text.contains("# The developer.\nname: dev"), "{text}");

        // Learned, then revoked.
        let rule = PermissionPolicy {
            run_commands: Some(PermissionRule::Patterns(vec!["npm test".into()])),
            ..Default::default()
        };
        writer.learn_for_agent(None, &from, &rule).unwrap();
        let def: AgentDef = parse_text(&from, &fs::read_to_string(&from).unwrap()).unwrap();
        assert_eq!(def.learned_permissions, rule);
        writer
            .revoke_for_agent(None, &from, "run_commands", Some("npm test"))
            .unwrap();
        let text = fs::read_to_string(&from).unwrap();
        assert!(!text.contains("learned_permissions"), "{text}");
        assert!(matches!(
            writer.revoke_for_agent(None, &from, "run_commands", None),
            Err(WriteError::UnknownRule(_))
        ));
    }

    #[test]
    fn revoke_rule_handles_modes_and_patterns() {
        let mut policy = PermissionPolicy {
            network: Some(PermissionRule::Mode(PermissionMode::Allow)),
            run_commands: Some(PermissionRule::Patterns(vec!["a".into(), "b".into()])),
            ..Default::default()
        };
        assert!(!revoke_rule(&mut policy, "network", Some("x")));
        assert!(revoke_rule(&mut policy, "run_commands", Some("a")));
        assert_eq!(
            policy.run_commands,
            Some(PermissionRule::Patterns(vec!["b".into()]))
        );
        assert!(revoke_rule(&mut policy, "network", None));
        assert!(!revoke_rule(&mut policy, "bogus", None));
    }

    #[test]
    fn names_and_slugs() {
        assert!(is_valid_name("dev-2.b_c"));
        assert!(!is_valid_name("../x"));
        assert!(!is_valid_name(".hidden"));
        assert!(!is_valid_name("a b"));
        assert_eq!(slugify("Mon App Été 2"), "mon-app-ete-2");
    }
}
