//! What an agent that only reads may do: the reviewer of a work (spec §8, "A review by an
//! agent"). Nothing is asked to the human: what is not allowed here is refused.
//!
//! It reads the workspace and the artifacts of its run, with the read-only tools and commands. The
//! rest of the disk is refused too, in a command as well: the journals of the task sit next to
//! its worktree, with the points the human kept for themselves and what the first agent said.

use std::path::{Component, Path, PathBuf};

use serde_json::Value;

use crate::commands::{self, Dialect};
use crate::{Category, Dirs, READ_TOOLS, categorize, inside, judge_read};
use crate::{PermissionPolicy, PolicyVerdict};

/// `Allow` or `Deny`, never `Ask`.
pub fn decide(tool: &str, input: &Value, dirs: &Dirs<'_>) -> PolicyVerdict {
    let allowed = if READ_TOOLS.contains(&tool) {
        judge_read(&PermissionPolicy::default(), tool, input, dirs) == PolicyVerdict::Allow
    } else {
        match categorize(tool, input).as_slice() {
            [touch] if touch.category == Category::RunCommands => touch
                .subject
                .as_deref()
                .is_some_and(|line| reads_inside(line, Dialect::of_tool(tool), dirs)),
            _ => false,
        }
    };
    if allowed {
        PolicyVerdict::Allow
    } else {
        PolicyVerdict::Deny
    }
}

/// Every command of the line only reads, and names nothing out of the folders.
fn reads_inside(line: &str, dialect: Dialect, dirs: &Dirs<'_>) -> bool {
    let Ok(parts) = commands::split(line, dialect) else {
        return false;
    };
    let roots: Vec<PathBuf> = dirs
        .workspace
        .iter()
        .chain(dirs.artifacts)
        .cloned()
        .collect();
    !parts.is_empty()
        && parts.iter().all(|part| {
            // `cd` alone goes to the home folder.
            let leaves = commands::changes_folder(part) && part.len() == 1;
            commands::is_read_only(part)
                && !leaves
                && part[1..].iter().all(|word| stays_inside(word, &roots))
        })
}

/// `word` may be a path, an option that holds one, or a text: what looks like a path out of the
/// folders is refused.
fn stays_inside(word: &str, roots: &[PathBuf]) -> bool {
    if names_variable(word) {
        return false;
    }
    if let Some(option) = word.strip_prefix('-') {
        // `-f../a` sticks a path to a letter: nothing tells where it starts.
        if !option.starts_with('-') && option.contains(['/', '\\', ':']) {
            return false;
        }
    }
    let value = word.split_once('=').map(|(_, value)| value);
    [Some(word), value].into_iter().flatten().all(|path| {
        let climbs = Path::new(path)
            .components()
            .any(|c| matches!(c, Component::ParentDir));
        !climbs && !path.ends_with("..") && inside(path, roots)
    })
}

/// `$HOME`, `${HOME}`, `%USERPROFILE%`: the shell puts a path there. A `$` that ends a pattern
/// is not one.
fn names_variable(word: &str) -> bool {
    let after = |mark: char| {
        word.split(mark).skip(1).any(|rest| {
            rest.starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '_' | '{' | '('))
        })
    };
    after('$') || (word.matches('%').count() > 1 && after('%'))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn verdict(tool: &str, input: &Value) -> PolicyVerdict {
        let root = if cfg!(windows) { "C:/" } else { "/" };
        let workspace = [PathBuf::from(format!("{root}data/run/work"))];
        let artifacts = [PathBuf::from(format!("{root}data/run/artifacts"))];
        let dirs = Dirs {
            workspace: &workspace,
            artifacts: &artifacts,
        };
        decide(tool, input, &dirs)
    }

    fn line(line: &str) -> PolicyVerdict {
        verdict("Bash", &json!({ "command": line }))
    }

    #[test]
    fn it_reads_the_work() {
        for tool in [
            ("Read", json!({"file_path": "src/search.ts"})),
            ("Grep", json!({"pattern": "accents"})),
            ("Glob", json!({"pattern": "src/**/*.ts"})),
        ] {
            assert_eq!(verdict(tool.0, &tool.1), PolicyVerdict::Allow, "{tool:?}");
        }
        for command in [
            "git diff HEAD~1..HEAD -- src/search.ts",
            "git log --oneline | head -20",
            "cat src/search.ts && grep -n 'foo$' src/a.ts",
            "sed -n '1,40p' src/search.ts",
        ] {
            assert_eq!(line(command), PolicyVerdict::Allow, "{command}");
        }
    }

    #[test]
    fn it_writes_nothing_and_asks_nothing() {
        for tool in [
            ("Write", json!({"file_path": "src/a.ts", "content": "x"})),
            ("Edit", json!({"file_path": "src/a.ts"})),
            ("Delete", json!({"path": "src/a.ts"})),
            ("WebFetch", json!({"url": "https://example.com"})),
            ("Whatever", json!({})),
        ] {
            assert_eq!(verdict(tool.0, &tool.1), PolicyVerdict::Deny, "{tool:?}");
        }
        for command in [
            "echo x > src/a.ts",
            "npm test",
            "git commit -am x",
            "git push",
            "rm src/a.ts",
            "sed -i s/a/b/ src/a.ts",
            "cat a.ts; rm a.ts",
        ] {
            assert_eq!(line(command), PolicyVerdict::Deny, "{command}");
        }
    }

    #[test]
    fn it_reads_nothing_else_of_the_disk() {
        for path in ["../../events.jsonl", "/etc/passwd", "~/.claude/a", ".."] {
            let read = json!({ "file_path": path });
            assert_eq!(verdict("Read", &read), PolicyVerdict::Deny, "{path}");
        }
        for command in [
            "cat ../../events.jsonl",
            "cat src/../../../events.jsonl",
            "cat /data/events.jsonl",
            "ls ..",
            "cd .. && cat events.jsonl",
            "cd && cat .claude/history",
            "cat $HOME/.claude/history",
            "cat ${HOME}/a",
            "type %USERPROFILE%\\a",
            "cat ~/a",
            "grep -f../../events.jsonl a",
            "grep --file=../../events.jsonl a",
            "git -C ../../.. log",
            "git diff --no-index a ../../events.jsonl",
        ] {
            assert_eq!(line(command), PolicyVerdict::Deny, "{command}");
        }
    }
}
