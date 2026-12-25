//! What an agent that only reads may do: the reviewer of a work (spec §8, "A review by an
//! agent"). Nothing is asked to the human: what is not allowed here is refused.
//!
//! It reads the workspace and the artifacts of its run, with the read-only tools and commands. The
//! rest of the disk is refused too, in a command as well: the journals of the task sit next to
//! its worktree, with the points the human kept for themselves and what the first agent said. A
//! link of the workspace that leads there is refused like the place itself ([`crate::contained`]).

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use serde_json::Value;

use crate::commands::{self, Dialect, Step};
use crate::contained::{Places, has_wildcard};
use crate::{Category, Dirs, PATH_FIELDS, READ_TOOLS, categorize, inside, judge_read, str_field};
use crate::{PermissionPolicy, PolicyVerdict};

/// The most folders followed for one agent.
const MAX_FOLDERS: usize = 64;

/// The folders an agent went to with `cd`. Some shells stay there from one command to the next.
#[derive(Debug, Default)]
pub struct Reached(BTreeSet<PathBuf>);

/// `Allow` or `Deny`, never `Ask`.
pub fn decide(tool: &str, input: &Value, dirs: &Dirs<'_>, reached: &mut Reached) -> PolicyVerdict {
    let roots: Vec<PathBuf> = dirs
        .workspace
        .iter()
        .chain(dirs.artifacts)
        .cloned()
        .collect();
    let places = Places::new(&roots, &reached.0);
    let allowed = if READ_TOOLS.contains(&tool) {
        judge_read(&PermissionPolicy::default(), tool, input, dirs) == PolicyVerdict::Allow
            && named(tool, input).all(|path| {
                // Pi reads `@a` as `a`.
                let bare = path.strip_prefix('@').unwrap_or(path);
                inside(bare, &roots) && places.hold(path) && places.hold(bare)
            })
    } else {
        match categorize(tool, input).as_slice() {
            [touch] if touch.category == Category::RunCommands => {
                let line = touch.subject.as_deref().unwrap_or_default();
                let end = after_reading(line, Dialect::of_tool(tool), &roots, places);
                if let Some(end) = &end {
                    let new = end.folders().iter().filter(|f| !roots.contains(f));
                    reached.0.extend(new.cloned());
                }
                end.is_some()
            }
            _ => false,
        }
    };
    if allowed {
        PolicyVerdict::Allow
    } else {
        PolicyVerdict::Deny
    }
}

/// The paths a reading tool is given. A `Glob` pattern names a folder up to its first wildcard.
fn named<'a>(tool: &str, input: &'a Value) -> impl Iterator<Item = &'a str> {
    let pattern = str_field(input, "pattern").filter(|_| tool == "Glob");
    let fixed = pattern.map(|p| p.split(['*', '?', '[', '{']).next().unwrap_or(p));
    let paths = PATH_FIELDS.iter().filter_map(|f| str_field(input, f));
    paths.chain(fixed)
}

/// Where the shell may be after `line`. `None` when a command of the line does more than reading,
/// or may read out of the folders.
fn after_reading(
    line: &str,
    dialect: Dialect,
    roots: &[PathBuf],
    mut places: Places,
) -> Option<Places> {
    let steps = commands::steps(line, dialect).ok()?;
    let mut listed = false;
    for step in &steps {
        let (name, args) = step.words.split_first()?;
        let name = name.to_ascii_lowercase();
        if !commands::is_read_only(&step.words) {
            return None;
        }
        // `git -C folder` reads the other paths from there.
        let mut from = None;
        if name == "git" {
            for pair in args.windows(2).filter(|pair| pair[0] == "-C") {
                from = Some(from.as_ref().unwrap_or(&places).after_going_to(&pair[1]));
            }
        }
        let here = from.as_ref().unwrap_or(&places);
        let stays = |word: &String| stays_inside(word, dialect, roots, here);
        if !args.iter().all(stays) {
            return None;
        }
        let through_links = follows_links(&name, args)
            || (dialect != Dialect::Posix && reads_what_it_is_given(&name, step, listed)?);
        if through_links && here.may_lead_out(starts(args, here)) {
            return None;
        }
        listed |= LISTS.contains(&name.as_str());
        if commands::changes_folder(&step.words) {
            places = gone_to(args, &places)?;
        }
    }
    (!steps.is_empty()).then_some(places)
}

/// Where `cd` with `args` may lead. `None`: nothing tells.
fn gone_to(args: &[String], places: &Places) -> Option<Places> {
    // `cd` alone goes to the home folder, `cd -` where the shell was before.
    let is_known = |word: &String| !matches!(word.as_str(), "-" | "+") && !has_wildcard(word);
    if !args.iter().all(is_known) {
        return None;
    }
    let mut after = None;
    for word in args.iter().filter(|word| !word.starts_with('-')) {
        after = Some(after.as_ref().unwrap_or(places).after_going_to(word));
    }
    after.filter(|places| places.folders().len() <= MAX_FOLDERS)
}

/// The commands of PowerShell that give files to the next one.
const LISTS: &[&str] = &[
    "get-childitem",
    "gci",
    "ls",
    "dir",
    "get-item",
    "gi",
    "resolve-path",
];

/// Whether a command of PowerShell opens the files that a list before it gives. `None`: what it
/// is given may name any file.
fn reads_what_it_is_given(name: &str, step: &Step, listed: bool) -> Option<bool> {
    match name {
        _ if !step.piped => Some(false),
        "get-content" | "gc" | "cat" | "type" => listed.then_some(true),
        "select-string" | "sls" => Some(listed),
        _ => Some(false),
    }
}

/// Whether the command goes through the links it finds in a folder.
fn follows_links(name: &str, args: &[String]) -> bool {
    let short = |letter: char| {
        let is_group = |a: &&String| a.starts_with('-') && !a.starts_with("--");
        args.iter().filter(is_group).any(|a| a.contains(letter))
    };
    let long = |start: &str| {
        let mut args = args.iter();
        args.any(|a| a.to_ascii_lowercase().starts_with(start))
    };
    match name {
        "grep" | "egrep" | "fgrep" => short('R') || long("--der"),
        "rg" => short('L') || long("--follow"),
        "find" => short('L') || long("-follow"),
        "tree" => short('l'),
        "ls" | "dir" | "gci" | "get-childitem" => short('L') || long("--der") || long("-fol"),
        _ => false,
    }
}

/// The folders a command goes through: those it names, else where it runs.
fn starts(args: &[String], places: &Places) -> Vec<PathBuf> {
    let all = places.folders();
    let named = args.iter().flat_map(|a| all.iter().map(move |f| f.join(a)));
    let named: Vec<PathBuf> = named.filter(|path| path.is_dir()).collect();
    if named.is_empty() || args.iter().any(|a| has_wildcard(a)) {
        all.to_vec()
    } else {
        named
    }
}

/// `word` may be a path, an option that holds one, or a text: what looks like a path out of the
/// folders is refused.
fn stays_inside(word: &str, dialect: Dialect, roots: &[PathBuf], places: &Places) -> bool {
    if names_variable(word) {
        return false;
    }
    if let Some(option) = word.strip_prefix('-')
        && !option.starts_with('-')
    {
        // `-f../a` sticks a path to a letter: nothing tells where it starts.
        if option.contains(['/', '\\', ':']) {
            return false;
        }
        let mut ends = option.char_indices().skip(1).map(|(at, _)| &option[at..]);
        if !ends.all(|end| places.hold(end)) {
            return false;
        }
    }
    let mut readings = vec![word.to_owned()];
    if dialect != Dialect::Posix {
        // PowerShell takes both slashes everywhere, and `a,b` for two files.
        let slashes = word.replace('\\', "/");
        readings.extend(slashes.split(',').map(str::to_owned));
        readings.push(slashes);
    }
    readings.iter().all(|word| {
        let value = word.split_once('=').map(|(_, value)| value);
        let mut paths = [Some(word.as_str()), value].into_iter().flatten();
        paths.all(|path| {
            let climbs = Path::new(path)
                .components()
                .any(|c| matches!(c, Component::ParentDir));
            !climbs && !path.ends_with("..") && inside(path, roots) && places.hold_word(path)
        })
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

    /// A workspace with a link to a folder outside it.
    struct Linked {
        tmp: tempfile::TempDir,
        reached: Reached,
    }

    impl Linked {
        fn new() -> Self {
            let tmp = tempfile::tempdir().unwrap();
            let at = |path: &str| tmp.path().join(path);
            for folder in ["work/src/deep", "work/plain", "private"] {
                std::fs::create_dir_all(at(folder)).unwrap();
            }
            std::fs::write(at("private/events.jsonl"), "secret").unwrap();
            std::fs::write(at("work/plain/a.ts"), "a").unwrap();
            link(&at("private"), &at("work/src/out"));
            link(&at("work/plain"), &at("work/src/in"));
            Self {
                tmp,
                reached: Reached::default(),
            }
        }

        fn says(&mut self, tool: &str, input: &Value) -> PolicyVerdict {
            let workspace = [self.tmp.path().join("work")];
            let dirs = Dirs {
                workspace: &workspace,
                artifacts: &[],
            };
            decide(tool, input, &dirs, &mut self.reached)
        }

        fn line(&mut self, tool: &str, line: &str) -> PolicyVerdict {
            self.says(tool, &json!({ "command": line }))
        }
    }

    #[cfg(windows)]
    fn link(target: &Path, link: &Path) {
        // A junction: a symlink needs rights that a developer may not have.
        let native = |path: &Path| path.display().to_string().replace('/', "\\");
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([native(link), native(target)])
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
    }

    #[cfg(unix)]
    fn link(target: &Path, link: &Path) {
        std::os::unix::fs::symlink(target, link).unwrap();
    }

    #[test]
    fn a_link_out_of_the_work_is_not_a_way_out() {
        let mut work = Linked::new();
        let full = work.tmp.path().join("work/src/out/events.jsonl");
        for (tool, input) in [
            ("Read", json!({"file_path": "src/out/events.jsonl"})),
            ("Read", json!({"path": "@src/out/events.jsonl"})),
            ("Read", json!({ "file_path": full })),
            ("Grep", json!({"pattern": "s", "path": "src/out"})),
            ("Glob", json!({"pattern": "src/out/*"})),
            ("LS", json!({"path": "src/out"})),
        ] {
            assert_eq!(work.says(tool, &input), PolicyVerdict::Deny, "{input}");
        }
        for line in [
            "cat src/out/events.jsonl",
            "cat src/o*/events.jsonl",
            "cat src/[o]ut/events.jsonl",
            "cat */out/events.jsonl",
            "cat src/**/events.jsonl",
            "cat .*/private/events.jsonl",
            "cd src && cat out/events.jsonl",
            "cd src/out",
            "cd -",
            "grep -r secret src/out",
            "grep -r secret src/*",
            "grep -R secret src",
            "grep -R secret",
            "rg -L secret",
            "find -L . -name '*.jsonl'",
            "git -C src grep --no-index secret out",
            "grep --file=src/out/events.jsonl a",
        ] {
            assert_eq!(work.line("Bash", line), PolicyVerdict::Deny, "{line}");
        }
        for line in [
            "Get-Content plain/a.ts,src/out/events.jsonl",
            r"Get-Content src\out\events.jsonl",
            "Get-ChildItem -Recurse src | Get-Content",
            "Get-ChildItem -Recurse src | Select-String secret",
            "Get-ChildItem -Recurse -FollowSymlink src",
            "Get-Content plain/a.ts | Get-Content",
        ] {
            assert_eq!(work.line("PowerShell", line), PolicyVerdict::Deny, "{line}");
        }
    }

    #[test]
    fn a_link_that_stays_in_the_work_is_read() {
        let mut work = Linked::new();
        let input = json!({"file_path": "src/in/a.ts"});
        assert_eq!(work.says("Read", &input), PolicyVerdict::Allow);
        for line in [
            "cat src/in/a.ts",
            "cd src && cat in/*.ts",
            "cd src/deep && ls",
            "grep -r foo src",
            "grep -Rn foo plain",
            "ls plain/*.ts",
            "grep -E '^a.*b?' plain/a.ts",
        ] {
            assert_eq!(work.line("Bash", line), PolicyVerdict::Allow, "{line}");
        }
        for line in [
            "Get-Content plain/a.ts | Select-String foo",
            "Get-Content plain/a.ts,src/in/a.ts",
        ] {
            assert_eq!(
                work.line("PowerShell", line),
                PolicyVerdict::Allow,
                "{line}"
            );
        }
    }

    #[test]
    fn a_shell_that_stays_where_it_went_is_followed() {
        let mut work = Linked::new();
        let read = "cat out/events.jsonl";
        // Nothing has this name where the agent starts.
        assert_eq!(work.line("Bash", read), PolicyVerdict::Allow);
        assert_eq!(work.line("Bash", "cd src"), PolicyVerdict::Allow);
        assert_eq!(work.line("Bash", read), PolicyVerdict::Deny);
        assert_eq!(work.line("Bash", "ls"), PolicyVerdict::Allow);
    }

    fn verdict(tool: &str, input: &Value) -> PolicyVerdict {
        let root = if cfg!(windows) { "C:/" } else { "/" };
        let workspace = [PathBuf::from(format!("{root}data/run/work"))];
        let artifacts = [PathBuf::from(format!("{root}data/run/artifacts"))];
        let dirs = Dirs {
            workspace: &workspace,
            artifacts: &artifacts,
        };
        decide(tool, input, &dirs, &mut Reached::default())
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
            "tree -o README.md",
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
