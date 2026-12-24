//! What a `git` command sends out, deletes or overwrites. Work that was never committed does not
//! come back: in doubt, the command counts as one that loses some.

use super::Risks;

/// Options of `git` that take the next word.
const TAKE_A_VALUE: &[&str] = &["-C", "-c", "--git-dir", "--work-tree", "--namespace"];

/// Options of `checkout` and `switch` that never touch a file that was changed. With any other
/// one, or an abbreviation, nobody checks: it counts.
const SAFE_CHECKOUT: &[&str] = &[
    "-b",
    "-c",
    "--create",
    "--orphan",
    "--detach",
    "-d",
    "-t",
    "--track",
    "--no-track",
    "-q",
    "--quiet",
    "--progress",
    "--no-progress",
    "--guess",
    "--no-guess",
];

/// The name of the sub-command and what follows it, after the options of `git` itself. `None`:
/// there is none.
pub(super) fn sub_command<'a>(
    args: &'a [String],
    risks: &mut Risks,
) -> Option<(String, &'a [String])> {
    let mut at = 0;
    while let Some(word) = args.get(at) {
        // An alias gives another name to any command.
        let mut configured = word.as_str();
        if TAKE_A_VALUE.contains(&word.as_str()) {
            at += 1;
            configured = args.get(at).map_or("", String::as_str);
        } else if !word.starts_with('-') {
            return Some((word.to_ascii_lowercase(), &args[at + 1..]));
        }
        risks.opaque |= configured.to_ascii_lowercase().contains("alias.");
        at += 1;
    }
    None
}

/// The risks of `git <name> <args>` itself, not those of the commands it is given to run.
pub(super) fn judge(name: &str, args: &[String], risks: &mut Risks) {
    let first = args.iter().find(|arg| !arg.starts_with('-'));
    let first = first.map(|arg| arg.to_ascii_lowercase());
    let first = first.as_deref().unwrap_or_default();
    match name {
        "push" | "send-pack" | "http-push" => risks.push = true,
        "lfs" | "subtree" => risks.push |= first == "push",
        "svn" => risks.push |= first == "dcommit",
        "p4" => risks.push |= first == "submit",
        "rm" => risks.delete = true,
        "clean" => risks.overwrites |= !is_dry_run(args),
        "reset" => {
            // `--hard` and `--merge`, that git also takes shortened.
            risks.overwrites |= long(args, "--h") || long(args, "--me");
        }
        "checkout" => risks.overwrites |= checkout_overwrites(args),
        "switch" => risks.overwrites |= !has_only_safe_options(args),
        "restore" => risks.overwrites |= restore_overwrites(args),
        "stash" => risks.overwrites |= matches!(first, "drop" | "clear"),
        "branch" => {
            let forced = |arg: &String| is_cluster(arg) && arg.contains(['D', 'M', 'C', 'f']);
            risks.overwrites |= args.iter().any(forced) || long(args, "--forc");
        }
        "tag" => {
            let forced = |arg: &String| is_cluster(arg) && arg.contains(['d', 'f']);
            risks.overwrites |=
                args.iter().any(forced) || long(args, "--d") || long(args, "--forc");
        }
        "worktree" => risks.overwrites |= first == "remove",
        "reflog" => risks.overwrites |= matches!(first, "expire" | "delete"),
        "gc" => risks.overwrites |= long(args, "--pr"),
        "prune" | "filter-branch" | "filter-repo" | "update-ref" | "checkout-index"
        | "read-tree" => risks.overwrites = true,
        other => risks.opaque |= other.contains(['$', '`', '%']),
    }
}

/// These run the commands they are given.
pub(super) fn runs_commands(name: &str) -> bool {
    matches!(
        name,
        "submodule" | "rebase" | "bisect" | "filter-branch" | "for-each-repo" | "difftool"
    )
}

/// `-fd`: short options, one letter each.
fn is_cluster(arg: &str) -> bool {
    arg.len() > 1 && arg.starts_with('-') && !arg.starts_with("--")
}

fn long(args: &[String], start: &str) -> bool {
    args.iter().any(|arg| arg.starts_with(start))
}

/// `git clean -n`. The value of `-e` is a pattern, not an option.
fn is_dry_run(args: &[String]) -> bool {
    let mut dry = false;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if arg == "--" {
            break;
        } else if arg == "--dry-run" {
            dry = true;
        } else if arg.starts_with("--no-") {
            return false;
        } else if arg == "--exclude" {
            args.next();
        } else if is_cluster(arg) {
            let (options, pattern) = match arg.split_once('e') {
                Some((options, pattern)) => (options, Some(pattern)),
                None => (arg.as_str(), None),
            };
            dry |= options.contains('n');
            if pattern == Some("") {
                args.next();
            }
        }
    }
    dry
}

fn has_only_safe_options(args: &[String]) -> bool {
    let options = args.iter().take_while(|arg| *arg != "--");
    options
        .filter(|arg| arg.starts_with('-') && *arg != "-")
        .all(|arg| SAFE_CHECKOUT.contains(&arg.as_str()))
}

/// `git checkout src` may name a folder as well as a branch: only a new branch, the one before
/// (`-`) or a line that says it names no file (`main --`) is known to keep the changes.
fn checkout_overwrites(args: &[String]) -> bool {
    if !has_only_safe_options(args) {
        return true;
    }
    if let Some(end) = args.iter().position(|arg| arg == "--") {
        return end + 1 < args.len();
    }
    let creates = |arg: &String| matches!(arg.as_str(), "-b" | "--orphan" | "--detach" | "-d");
    let mut named = args.iter().filter(|arg| !arg.starts_with('-'));
    !args.iter().any(creates) && named.next().is_some()
}

/// `--staged` alone only changes what the next commit holds.
fn restore_overwrites(args: &[String]) -> bool {
    let short = |letter: char| args.iter().any(|a| is_cluster(a) && a.contains(letter));
    let staged = short('S') || long(args, "--st");
    !staged || short('W') || long(args, "--w")
}

#[cfg(test)]
mod tests {
    use crate::commands::Dialect;
    use crate::risks::{Risks, is_harmless, of_line};

    const DIALECTS: [Dialect; 3] = [Dialect::Posix, Dialect::PowerShell, Dialect::Unknown];

    #[test]
    fn work_that_was_never_committed_does_not_come_back() {
        for line in [
            "git clean -fd",
            "git clean -f -e -n",
            "git clean -fen",
            "git clean -f --exclude -n",
            "git clean -n --no-dry-run -f",
            "git clean -f -- -n",
            "git reset --hard",
            "git reset --har HEAD~1",
            "git reset --merge",
            "git checkout -- .",
            "git checkout .",
            "git checkout src",
            "git checkout HEAD~1 a.rs",
            "git checkout -f main",
            "git checkout -qf main",
            "git checkout -B main origin/main",
            "git checkout --theirs a.rs",
            "git switch --discard-changes main",
            "git switch -C main",
            "git restore a.rs",
            "git restore --source=HEAD~1 .",
            "git restore --staged --worktree a.rs",
            "git restore -SW a.rs",
            "git stash drop",
            "git stash clear",
            "git stash -q drop",
            "git branch -D old",
            "git branch -d --force old",
            "git branch -f main HEAD~3",
            "git tag -d v1",
            "git worktree remove ../x --force",
            "git reflog expire --all",
            "git gc --prune=now",
            "git -C ../other reset --hard",
            "git.exe reset --hard",
            "cd a && git reset --hard",
            "sh -c 'git reset --hard'",
            "git submodule foreach git reset --hard",
            "git submodule foreach 'git clean -fd'",
        ] {
            for dialect in DIALECTS {
                assert!(of_line(line, dialect).overwrites, "{dialect:?} {line}");
                assert!(!is_harmless(line, dialect), "{dialect:?} {line}");
            }
        }
    }

    #[test]
    fn a_push_in_every_form() {
        for line in [
            "git push --dry-run",
            "git push -f",
            "git lfs push origin main",
            "git subtree push --prefix a origin b",
            "git send-pack origin",
            "git svn dcommit",
            "git submodule foreach 'git push'",
            "git rebase main --exec 'git push'",
            "git bisect run git push",
        ] {
            assert!(of_line(line, Dialect::Posix).push, "{line}");
        }
    }

    #[test]
    fn the_rest_of_git_keeps_everything() {
        for line in [
            "git status",
            "git clean -n",
            "git clean -nfd",
            "git clean --dry-run -e x",
            "git reset HEAD a.rs",
            "git reset --soft HEAD~1",
            "git reset --mixed",
            "git checkout",
            "git checkout -",
            "git checkout -b new origin/main",
            "git checkout main --",
            "git checkout --detach v1",
            "git switch main",
            "git switch -c new",
            "git restore --staged a.rs",
            "git stash",
            "git stash push -m drop",
            "git stash pop",
            "git branch new",
            "git branch -d merged",
            "git branch --format x",
            "git tag v1",
            "git worktree add ../x",
            "git gc",
            "git commit -m 'git push'",
            "git rebase main",
        ] {
            assert_eq!(of_line(line, Dialect::Posix), Risks::default(), "{line}");
        }
    }

    #[test]
    fn an_alias_hides_what_runs() {
        for line in [
            "git -c alias.x=push x",
            "git --config-env=alias.x=NAME x",
            "git $SUB",
        ] {
            assert!(of_line(line, Dialect::Posix).opaque, "{line}");
        }
    }
}
