//! "Always" for a whole folder: which folders a request may open, and the rule that does it.
//!
//! The rule is a pattern of `edit_files` that ends with `*` right after a folder
//! (`C:\Temp\*`). It is compared as a path, not as text: case and separators do not matter on
//! Windows, and a path that climbs with `..` never matches. What may be edited there may be
//! read too.

use std::path::{Component, Path, PathBuf};

use honeypot_config::model::{PermissionPolicy, PermissionRule};
use honeypot_core::FOLDER_GRANT;
use serde_json::Value;

use crate::{Category, categorize, glob_match, within};

/// The places of this computer that bound what is offered.
#[derive(Debug, Clone, Default)]
pub struct Places {
    /// The person's home folder: neither it nor what holds it is ever opened as a whole.
    pub home: Option<PathBuf>,
    /// The folder of temporary files: offered as a whole, but nothing above it.
    pub temp: Option<PathBuf>,
    /// Where the agent works: what holds it is not offered.
    pub workdir: Option<PathBuf>,
}

impl Places {
    /// Those of the current user.
    pub fn here(workdir: Option<&str>) -> Self {
        Self {
            home: std::env::home_dir().filter(|p| p.is_absolute()),
            temp: Some(std::env::temp_dir()),
            workdir: workdir.map(PathBuf::from),
        }
    }

    /// Opening `folder` would open far more than the human has in mind.
    fn too_wide(&self, folder: &Path) -> bool {
        let holds = |place: &Option<PathBuf>| place.as_deref().is_some_and(|p| within(p, folder));
        folder.parent().is_none()
            || holds(&self.home)
            || holds(&self.workdir)
            || (holds(&self.temp) && !self.is_temp(folder))
    }

    fn is_temp(&self, folder: &Path) -> bool {
        self.temp
            .as_deref()
            .is_some_and(|t| within(folder, t) && within(t, folder))
    }
}

/// An absolute path that does not climb, and that a pattern can hold as it is.
fn plain(text: &str) -> Option<&Path> {
    let path = Path::new(text);
    let climbs = path.components().any(|c| c == Component::ParentDir);
    (path.is_absolute() && !climbs && !text.contains('*')).then_some(path)
}

/// The file a request edits, when the request does nothing else.
fn edited_file(tool: &str, input: &Value) -> Option<String> {
    if tool == FOLDER_GRANT {
        return None;
    }
    match categorize(tool, input).as_slice() {
        [touch] if touch.category == Category::EditFiles => touch.subject.clone(),
        _ => None,
    }
}

/// The folders "always" may open for this request, nearest first, two at most: the one of the
/// file, then the folder of temporary files when it is in there, else the one above.
pub fn offered(tool: &str, input: &Value, places: &Places) -> Vec<String> {
    let Some(file) = edited_file(tool, input) else {
        return Vec::new();
    };
    let Some(path) = plain(&file) else {
        return Vec::new();
    };
    let above: Vec<&Path> = path
        .ancestors()
        .skip(1)
        .take_while(|folder| !places.too_wide(folder))
        .collect();
    let second = above
        .iter()
        .skip(1)
        .find(|folder| places.is_temp(folder))
        .or(above.get(1));
    above
        .first()
        .into_iter()
        .chain(second)
        .map(|folder| folder.to_string_lossy().into_owned())
        .collect()
}

/// The pattern that opens `folder`, written with the separator it already uses.
pub fn pattern(folder: &str) -> String {
    let separator = if folder.contains('\\') { '\\' } else { '/' };
    format!("{}{separator}*", folder.trim_end_matches(['/', '\\']))
}

/// The rule that opens `folder`, or `None` when the request does not edit a file in it, or when
/// the folder is too wide (a drive, the home folder).
pub fn rule(
    tool: &str,
    input: &Value,
    folder: &str,
    places: &Places,
) -> Option<(Category, PermissionRule)> {
    let file = edited_file(tool, input)?;
    let (file, root) = (plain(&file)?, plain(folder)?);
    (within(file, root) && !within(root, file) && !places.too_wide(root)).then(|| {
        (
            Category::EditFiles,
            PermissionRule::Patterns(vec![pattern(folder)]),
        )
    })
}

/// The folder a pattern opens.
fn folder_of(pattern: &str) -> Option<&Path> {
    let folder = pattern.strip_suffix('*')?;
    if folder.ends_with(['/', '\\']) {
        plain(folder)
    } else {
        None
    }
}

/// True when `pattern` of `edit_files` covers the file `path`.
pub(crate) fn covers(pattern: &str, path: &str) -> bool {
    if pattern == path {
        return true;
    }
    let file = Path::new(path);
    if file.components().any(|c| c == Component::ParentDir) {
        return false;
    }
    match folder_of(pattern) {
        Some(folder) => within(file, folder),
        None => glob_match(pattern, path),
    }
}

/// The folders `policy` opens for editing.
pub(crate) fn opened(policy: &PermissionPolicy) -> Vec<PathBuf> {
    match &policy.edit_files {
        Some(PermissionRule::Patterns(patterns)) => patterns
            .iter()
            .filter_map(|p| folder_of(p))
            .map(Path::to_owned)
            .collect(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{Dirs, PolicyVerdict, allowed_by, evaluate};

    /// `/a/b` as an absolute path of this system.
    fn abs(path: &str) -> String {
        if cfg!(windows) {
            format!("C:{}", path.replace('/', "\\"))
        } else {
            path.to_owned()
        }
    }

    fn places() -> Places {
        Places {
            home: Some(abs("/users/me").into()),
            temp: Some(abs("/users/me/local/temp").into()),
            workdir: Some(abs("/users/me/data/run").into()),
        }
    }

    fn offers(path: &str) -> Vec<String> {
        offered("Edit", &json!({ "file_path": path }), &places())
    }

    #[test]
    fn the_folder_of_the_file_then_a_wider_one() {
        let temp = abs("/users/me/local/temp");
        assert_eq!(
            offers(&abs("/users/me/local/temp/a/x.py")),
            [abs("/users/me/local/temp/a"), temp.clone()]
        );
        // However deep the file is, the temporary folder stays one click away.
        assert_eq!(
            offers(&abs("/users/me/local/temp/a/b/c/x.py")),
            [abs("/users/me/local/temp/a/b/c"), temp.clone()]
        );
        assert_eq!(offers(&abs("/users/me/local/temp/x.py")), [temp]);
        assert_eq!(
            offers(&abs("/srv/a/b/x.py")),
            [abs("/srv/a/b"), abs("/srv/a")]
        );
    }

    #[test]
    fn nothing_too_wide_is_offered_or_accepted() {
        assert!(offers(&abs("/x.py")).is_empty());
        assert!(offers(&abs("/users/me/x.py")).is_empty());
        // Above is the folder that holds the working folder of the agent.
        assert_eq!(
            offers(&abs("/users/me/data/other/x.py")),
            [abs("/users/me/data/other")]
        );
        assert!(offers("src/x.py").is_empty());
        assert!(offers(&abs("/srv/a/../b/x.py")).is_empty());

        let input = json!({ "file_path": abs("/users/me/local/temp/a/x.py") });
        let accepted = |folder: &str| rule("Edit", &input, &abs(folder), &places()).is_some();
        assert!(accepted("/users/me/local/temp"));
        for folder in [
            "/",
            "/users",
            "/users/me",
            "/users/me/local",
            "/srv",
            "/users/me/local/temp/a/x.py",
        ] {
            assert!(!accepted(folder), "{folder}");
        }
        let command = json!({ "command": "touch x" });
        assert!(rule("Bash", &command, &abs("/srv"), &places()).is_none());
    }

    #[test]
    fn the_rule_covers_the_folder_and_nothing_else() {
        let input = json!({ "file_path": abs("/srv/tmp/a/x.py") });
        let (category, rule) = rule("Edit", &input, &abs("/srv/tmp"), &places()).unwrap();
        let policy = category.policy_with(rule);
        let dirs = Dirs::default();
        let edits = |path: &str| {
            let input = json!({ "file_path": path });
            let learned = allowed_by(&policy, "Write", &input, &dirs);
            let judged = evaluate(&policy, "Write", &input, &dirs) == PolicyVerdict::Allow;
            assert_eq!(learned, judged, "{path}");
            learned
        };
        assert!(edits(&abs("/srv/tmp/a/x.py")));
        assert!(edits(&abs("/srv/tmp/b/c/y.py")));
        assert!(!edits(&abs("/srv/tmp2/y.py")));
        assert!(!edits(&abs("/srv/tmp/../secret")));
        if cfg!(windows) {
            assert!(edits("c:/SRV/Tmp/y.py"));
        }

        // An agent reads a file before it edits it.
        let read = |path: &str| {
            let input = json!({ "file_path": abs(path) });
            allowed_by(&policy, "Read", &input, &dirs)
                && evaluate(&policy, "Read", &input, &dirs) == PolicyVerdict::Allow
        };
        assert!(read("/srv/tmp/b/y.py"));
        assert!(!read("/srv/other/y.py"));
    }

    /// Windows only, and only where the folder of temporary files is given in its short form.
    #[test]
    fn a_short_name_and_its_long_form_are_one_folder() {
        let temp = std::env::temp_dir();
        if !cfg!(windows) || !temp.to_string_lossy().contains('~') {
            return;
        }
        let long = temp.canonicalize().unwrap();
        let long = PathBuf::from(long.to_string_lossy().trim_start_matches(r"\\?\"));
        assert_ne!(long, temp);
        let text = |p: &Path| p.to_string_lossy().into_owned();
        // The file does not exist yet: only its folder can be looked up.
        let (short_file, long_file) = (temp.join("hp-none/x.py"), long.join("hp-none/x.py"));
        assert!(covers(&pattern(&text(&temp)), &text(&long_file)));
        assert!(covers(&pattern(&text(&long)), &text(&short_file)));
        // The home folder stays closed in both forms.
        let input = json!({ "file_path": short_file });
        let here = Places::here(None);
        let short_home = temp.ancestors().nth(3).unwrap();
        assert!(rule("Edit", &input, &text(short_home), &here).is_none());
        assert!(rule("Edit", &input, &text(&temp), &here).is_some());
    }

    #[test]
    fn the_workspace_stays_free_next_to_a_learned_folder() {
        let learned = Category::EditFiles
            .policy_with(PermissionRule::Patterns(vec![pattern(&abs("/srv/tmp"))]));
        let policy = PermissionPolicy::default().taught(&learned);
        let workspace = [PathBuf::from(abs("/work"))];
        let dirs = Dirs {
            workspace: &workspace,
            artifacts: &[],
        };
        let verdict =
            |path: &str| evaluate(&policy, "Edit", &json!({ "file_path": abs(path) }), &dirs);
        assert_eq!(verdict("/work/a.rs"), PolicyVerdict::Allow);
        assert_eq!(verdict("/srv/tmp/a.rs"), PolicyVerdict::Allow);
        assert_eq!(verdict("/etc/a"), PolicyVerdict::Ask);
    }
}
