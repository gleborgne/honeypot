//! Shell command analysis for the `run_commands` policy (spec §5).
//!
//! An agent often chains harmless commands (`cd src && ls; git status`). To judge
//! such a line, it is split into its simple commands ([`split`]); each one is judged
//! on its own and the line is allowed only when every part is.
//!
//! The splitter is deliberately conservative: anything it cannot reason about
//! (command or process substitution, redirection to a real file, sub-shells and
//! script blocks, unbalanced quotes, background `&`, variable as command name,
//! `VAR=value` prefixes…) makes it return [`Unsafe`], and the caller then applies
//! the plain rule to the whole line, which never allows through a pattern.
//!
//! [`is_read_only`] holds the **built-in list of read-only commands** that are
//! allowed whenever `run_commands` is not `deny`. Permissions are a guard rail
//! against honest mistakes, not a sandbox (§5): the list only holds commands that
//! cannot write or run other programs with the arguments they are given.

/// The tool that runs a command line in a shell nobody named.
pub const UNKNOWN_SHELL: &str = "Shell";

/// Shell dialect of a command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    /// sh / bash (Claude's `Bash` tool, Git Bash on Windows, Codex): `\` escapes,
    /// backticks are command substitution.
    Posix,
    /// PowerShell (Claude's `PowerShell` tool): the backtick escapes, `\` is literal.
    PowerShell,
    /// The agent does not say which shell runs the line (the `Shell` tool of an ACP agent). It
    /// is split only when every shell reads it the same way.
    Unknown,
}

impl Dialect {
    /// Dialect used by a harness tool.
    pub fn of_tool(tool: &str) -> Self {
        if tool.eq_ignore_ascii_case("powershell") {
            Self::PowerShell
        } else if tool == UNKNOWN_SHELL {
            Self::Unknown
        } else {
            Self::Posix
        }
    }
}

/// The line cannot be split safely.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unsafe;

/// One simple command: its words with quotes removed, redirections to
/// `/dev/null`-like targets dropped.
pub type Part = Vec<String>;

/// One simple command of a line, with what the human needs to read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub words: Part,
    /// Exactly what the agent wrote: quotes and redirections included.
    pub source: String,
    /// It reads what the command before it prints (`… | this`).
    pub piped: bool,
}

/// Redirection targets that discard or merge output (never a real file).
const HARMLESS_TARGETS: &[&str] = &["/dev/null", "NUL", "nul", "$null", "&1", "&2"];

/// Splits `line` on `&&`, `||`, `;`, `|` and newlines. Empty parts are dropped.
pub fn split(line: &str, dialect: Dialect) -> Result<Vec<Part>, Unsafe> {
    Ok(steps(line, dialect)?.into_iter().map(|s| s.words).collect())
}

/// Like [`split`], keeping the text of each command and whether a pipe feeds it.
pub fn steps(line: &str, dialect: Dialect) -> Result<Vec<Step>, Unsafe> {
    if dialect == Dialect::Unknown {
        // For `cmd`, `'` does not quote, `^` escapes and `%` names a variable.
        if line.contains(['\'', '^', '%']) {
            return Err(Unsafe);
        }
        let read = steps(line, Dialect::Posix)?;
        return if steps(line, Dialect::PowerShell)? == read {
            Ok(read)
        } else {
            Err(Unsafe)
        };
    }
    let chars: Vec<char> = line.chars().collect();
    let mut parts: Vec<Step> = Vec::new();
    // Where the command being read starts, and whether a pipe feeds it.
    let mut start = 0;
    let mut piped = false;
    let mut words: Part = Vec::new();
    let mut word = String::new();
    // A word is open (even empty, after `''`).
    let mut in_word = false;
    let escape = match dialect {
        Dialect::PowerShell => '`',
        Dialect::Posix | Dialect::Unknown => '\\',
    };
    let mut i = 0;

    fn end_word(words: &mut Part, word: &mut String, in_word: &mut bool) {
        if *in_word {
            words.push(std::mem::take(word));
            *in_word = false;
        }
    }
    fn end_part(parts: &mut Vec<Step>, words: &mut Part, source: &[char], piped: &mut bool) {
        // Nothing between two operators (`a |` then a new line, then `b`): the pipe still holds.
        if !words.is_empty() {
            parts.push(Step {
                words: std::mem::take(words),
                source: source.iter().collect::<String>().trim().to_owned(),
                piped: std::mem::take(piped),
            });
        }
    }

    while i < chars.len() {
        let c = chars[i];
        match c {
            _ if c == escape => {
                let next = *chars.get(i + 1).ok_or(Unsafe)?;
                if next == '\n' {
                    // Line continuation.
                    i += 2;
                    continue;
                }
                word.push(next);
                in_word = true;
                i += 2;
            }
            '\'' => {
                let close = chars[i + 1..]
                    .iter()
                    .position(|&c| c == '\'')
                    .ok_or(Unsafe)?;
                word.extend(&chars[i + 1..i + 1 + close]);
                in_word = true;
                i += close + 2;
            }
            '"' => {
                i += 1;
                loop {
                    let c = *chars.get(i).ok_or(Unsafe)?;
                    match c {
                        '"' => break,
                        '$' if chars.get(i + 1) == Some(&'(') => return Err(Unsafe),
                        '`' if dialect == Dialect::Posix => return Err(Unsafe),
                        _ if c == escape => {
                            word.push(*chars.get(i + 1).ok_or(Unsafe)?);
                            i += 2;
                            continue;
                        }
                        _ => word.push(c),
                    }
                    i += 1;
                }
                in_word = true;
                i += 1;
            }
            ' ' | '\t' | '\r' => {
                end_word(&mut words, &mut word, &mut in_word);
                i += 1;
            }
            '\n' | ';' => {
                end_word(&mut words, &mut word, &mut in_word);
                end_part(&mut parts, &mut words, &chars[start..i], &mut piped);
                i += 1;
                start = i;
            }
            '|' => {
                end_word(&mut words, &mut word, &mut in_word);
                end_part(&mut parts, &mut words, &chars[start..i], &mut piped);
                piped = chars.get(i + 1) != Some(&'|');
                i += if piped { 1 } else { 2 };
                start = i;
            }
            '&' => {
                if chars.get(i + 1) == Some(&'&') {
                    end_word(&mut words, &mut word, &mut in_word);
                    end_part(&mut parts, &mut words, &chars[start..i], &mut piped);
                    i += 2;
                    start = i;
                } else if chars.get(i + 1) == Some(&'>') && !in_word {
                    // `&>file`: both streams.
                    i = redirection(&chars, i + 1)?;
                } else {
                    // Background job, or PowerShell's call operator.
                    return Err(Unsafe);
                }
            }
            '>' => {
                // A pending all-digits (or `*`) word is the redirected stream.
                if in_word && !(word.chars().all(|c| c.is_ascii_digit()) || word == "*") {
                    end_word(&mut words, &mut word, &mut in_word);
                } else {
                    word.clear();
                    in_word = false;
                }
                i = redirection(&chars, i)?;
            }
            '#' if !in_word => {
                // Comment until the end of the line.
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            '`' | '<' | '(' | ')' | '{' | '}' => return Err(Unsafe),
            '$' if chars.get(i + 1) == Some(&'(') => return Err(Unsafe),
            _ => {
                word.push(c);
                in_word = true;
                i += 1;
            }
        }
    }
    end_word(&mut words, &mut word, &mut in_word);
    end_part(&mut parts, &mut words, &chars[start..], &mut piped);
    for part in &parts {
        let name = &part.words[0];
        // A variable or an assignment in command position: cannot tell what runs.
        if name.contains('$') || name.contains('=') {
            return Err(Unsafe);
        }
    }
    Ok(parts)
}

/// Parses a redirection starting at the `>` at `start`; returns the index after its
/// target. Only harmless targets are accepted.
fn redirection(chars: &[char], start: usize) -> Result<usize, Unsafe> {
    let mut i = start + 1;
    if matches!(chars.get(i), Some('>' | '|')) {
        i += 1;
    }
    if chars.get(i) == Some(&'&') {
        // `>&1`, `>&2`.
        let digits: String = chars[i + 1..]
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if digits.is_empty() {
            return Err(Unsafe);
        }
        return check_target(&format!("&{digits}"), i + 1 + digits.len());
    }
    while matches!(chars.get(i), Some(' ' | '\t')) {
        i += 1;
    }
    let target: String = chars[i..]
        .iter()
        .take_while(|c| !c.is_whitespace() && !matches!(c, ';' | '|' | '&' | '\'' | '"'))
        .collect();
    let next = i + target.chars().count();
    check_target(&target, next)
}

fn check_target(target: &str, next: usize) -> Result<usize, Unsafe> {
    if HARMLESS_TARGETS.contains(&target) {
        Ok(next)
    } else {
        Err(Unsafe)
    }
}

/// Read-only commands, compared case-insensitively (PowerShell and Windows names).
/// Commands whose arguments can make them write or run programs are checked by
/// [`is_read_only`].
const READ_ONLY: &[&str] = &[
    // Navigation and listing.
    "cd",
    "pwd",
    "ls",
    "dir",
    "stat",
    "realpath",
    "basename",
    "dirname",
    // Reading files.
    "cat",
    "type",
    "head",
    "tail",
    "wc",
    "grep",
    "egrep",
    "fgrep",
    "findstr",
    // Output and lookup.
    "echo",
    "printf",
    "which",
    "where.exe",
    "true",
    // PowerShell cmdlets and their aliases.
    "get-childitem",
    "gci",
    "get-content",
    "gc",
    "select-string",
    "sls",
    "get-location",
    "gl",
    "set-location",
    "sl",
    "get-item",
    "gi",
    "test-path",
    "resolve-path",
    "select-object",
    "select",
    "measure-object",
    "measure",
    "format-table",
    "ft",
    "format-list",
    "fl",
    "out-string",
    "write-output",
    "write",
    "write-host",
];

/// `git` sub-commands that only read.
const GIT_READ_ONLY: &[&str] = &[
    "status",
    "diff",
    "log",
    "show",
    "ls-files",
    "rev-parse",
    "blame",
    "grep",
];

/// Flags of `git branch` that only list.
const GIT_BRANCH_LIST_FLAGS: &[&str] = &[
    "--list",
    "-l",
    "-a",
    "--all",
    "-r",
    "--remotes",
    "-v",
    "-vv",
    "--verbose",
    "--show-current",
    "--no-color",
    "--color",
];

/// True when `part` is on the built-in read-only list.
pub fn is_read_only(part: &[String]) -> bool {
    let Some(name) = part.first() else {
        return false;
    };
    let args = &part[1..];
    let lower = name.to_ascii_lowercase();
    match lower.as_str() {
        "git" => git_read_only(args),
        // `-exec`, `-ok`, `-delete`, `-fprint`… run programs or write files.
        "find" => !args.iter().any(|a| {
            let a = a.to_ascii_lowercase();
            a.starts_with("-exec")
                || a.starts_with("-ok")
                || a == "-delete"
                || a.starts_with("-fprint")
                || a == "-fls"
        }),
        // `--pre` runs a program on every file, `--hostname-bin` once.
        "rg" => !args
            .iter()
            .any(|a| a.starts_with("--pre") || a.starts_with("--hostname-bin")),
        // `-o` writes a file, `-R` one in each folder.
        "tree" => !args
            .iter()
            .any(|a| a.starts_with("--o") || has_short(a, &['o', 'R'])),
        "sed" => sed_prints(args),
        _ => READ_ONLY.contains(&lower.as_str()),
    }
}

/// Whether `arg` is a group of short options with one of `letters`.
fn has_short(arg: &str, letters: &[char]) -> bool {
    arg.starts_with('-') && !arg.starts_with("--") && arg.contains(letters)
}

/// True when `sed` only prints lines (`sed -n '10,60p' file`). Every other use may write a file
/// (`-i`, the `w` command) or run a program (the `e` command).
fn sed_prints(args: &[String]) -> bool {
    let mut script = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-n" | "-E" | "-r" | "-nE" | "-nr" | "-En" | "-rn" | "-s" | "--quiet" | "--silent" => {}
            "-e" | "-ne" => {
                let Some(next) = args.next().filter(|s| prints_lines(s)) else {
                    return false;
                };
                script = Some(next);
            }
            flag if flag.starts_with('-') => return false,
            text if script.is_none() => {
                if !prints_lines(text) {
                    return false;
                }
                script = Some(arg);
            }
            // A file to read.
            _ => {}
        }
    }
    script.is_some()
}

/// A `sed` script made only of `p`, `d`, `q` and `=`, on lines named by number, `$` or a plain
/// `/pattern/` (no backslash, no bracket: where those end is not worth guessing).
fn prints_lines(script: &str) -> bool {
    script.split(';').all(|command| {
        let mut rest = command.trim();
        loop {
            if let Some(pattern) = rest.strip_prefix('/') {
                match pattern.split_once('/') {
                    Some((text, after)) if !text.contains(['\\', '[']) => rest = after,
                    _ => return false,
                }
            } else {
                rest = rest.trim_start_matches(|c: char| c.is_ascii_digit() || c == '$');
            }
            match rest.strip_prefix(',') {
                Some(after) => rest = after,
                None => break,
            }
        }
        matches!(rest.trim(), "p" | "d" | "q" | "=")
    })
}

/// True when `part` changes the folder the next commands run in.
pub fn changes_folder(part: &[String]) -> bool {
    part.first().is_some_and(|name| {
        matches!(
            name.to_ascii_lowercase().as_str(),
            "cd" | "sl" | "set-location"
        )
    })
}

fn git_read_only(args: &[String]) -> bool {
    let mut i = 0;
    // Global options that do not change what runs.
    loop {
        match args.get(i).map(String::as_str) {
            Some("--no-pager") => i += 1,
            Some("-C") => i += 2,
            _ => break,
        }
    }
    let Some(sub) = args.get(i) else {
        return false;
    };
    let rest = args.get(i + 1..).unwrap_or_default();
    // `--output=FILE` writes; `-O`/`--open-files-in-pager` (grep) runs a program. Git takes the
    // start of a long option, and `-nO` for `-n -O`.
    let writes = rest.iter().any(|a| {
        a.starts_with("--out")
            || a.starts_with("--op")
            || a.starts_with("-O")
            || (sub == "grep" && has_short(a, &['O']))
    });
    match sub.as_str() {
        "branch" => rest
            .iter()
            .all(|a| GIT_BRANCH_LIST_FLAGS.contains(&a.as_str())),
        s => GIT_READ_ONLY.contains(&s) && !writes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<Vec<String>> {
        split(line, Dialect::Posix).expect("splits")
    }

    fn ps(line: &str) -> Result<Vec<Part>, Unsafe> {
        split(line, Dialect::PowerShell)
    }

    fn v(parts: &[&[&str]]) -> Vec<Vec<String>> {
        parts
            .iter()
            .map(|p| p.iter().map(|w| (*w).to_owned()).collect())
            .collect()
    }

    #[test]
    fn splits_on_every_operator() {
        assert_eq!(
            words("cd src && ls crates 2>/dev/null; ls; git ls-files | grep -i cli"),
            v(&[
                &["cd", "src"],
                &["ls", "crates"],
                &["ls"],
                &["git", "ls-files"],
                &["grep", "-i", "cli"],
            ])
        );
        assert_eq!(words("a || b\nc"), v(&[&["a"], &["b"], &["c"]]));
        assert_eq!(words("  ;; "), Vec::<Vec<String>>::new());
    }

    #[test]
    fn quotes_keep_operators_literal() {
        assert_eq!(
            words(r#"grep "a && b; c|d" 'x > y' file"#),
            v(&[&["grep", "a && b; c|d", "x > y", "file"]])
        );
        assert_eq!(
            words(r#"echo it\'s "say \"hi\"""#),
            v(&[&["echo", "it's", r#"say "hi""#]])
        );
        assert_eq!(words("echo ''"), v(&[&["echo", ""]]));
        assert_eq!(words("echo a\\\nb"), v(&[&["echo", "ab"]]));
        assert_eq!(words("ls # comment && rm -rf /"), v(&[&["ls"]]));
    }

    #[test]
    fn harmless_redirections_are_dropped() {
        assert_eq!(words("cargo test 2>&1"), v(&[&["cargo", "test"]]));
        assert_eq!(words("ls >/dev/null 2> /dev/null"), v(&[&["ls"]]));
        assert_eq!(words("ls &>/dev/null"), v(&[&["ls"]]));
        assert_eq!(words("dir 2>NUL"), v(&[&["dir"]]));
        assert_eq!(
            ps("Get-ChildItem 2>$null").unwrap(),
            v(&[&["Get-ChildItem"]])
        );
        assert_eq!(ps("gci *>$null").unwrap(), v(&[&["gci"]]));
    }

    #[test]
    fn unsafe_lines() {
        for line in [
            "echo $(rm -rf /)",
            "echo `rm -rf /`",
            r#"echo "$(whoami)""#,
            r#"echo "`whoami`""#,
            "echo hi > out.txt",
            "echo hi >> out.txt",
            "echo hi>out.txt",
            "ls 2>err.log",
            "cat < secret",
            "cat <<EOF",
            "diff <(ls a) <(ls b)",
            "(cd x && rm y)",
            "{ ls; }",
            "sleep 10 &",
            "echo 'unterminated",
            r#"echo "unterminated"#,
            "echo trailing\\",
            "$CMD arg",
            "FOO=bar cargo test",
            "ls >&",
        ] {
            assert_eq!(split(line, Dialect::Posix), Err(Unsafe), "{line}");
        }
        for line in [
            "Get-ChildItem | ForEach-Object { Remove-Item $_ }",
            "& 'C:\\tool.exe'",
            "Get-Content $(Get-Item x)",
            "echo hi > out.txt",
        ] {
            assert_eq!(ps(line), Err(Unsafe), "{line}");
        }
    }

    #[test]
    fn powershell_escapes_with_backtick_and_keeps_backslashes() {
        assert_eq!(
            ps(r"Get-Content C:\repo\a.txt; Select-String -Pattern `; x").unwrap(),
            v(&[
                &["Get-Content", r"C:\repo\a.txt"],
                &["Select-String", "-Pattern", ";", "x"],
            ])
        );
    }

    #[test]
    fn steps_keep_what_the_agent_wrote() {
        let steps = steps(
            "cd src && cat 'a b' 2>/dev/null | sort || ls\ncat x |\n wc",
            Dialect::Posix,
        )
        .expect("splits");
        let seen: Vec<_> = steps.iter().map(|s| (s.source.as_str(), s.piped)).collect();
        assert_eq!(
            seen,
            [
                ("cd src", false),
                ("cat 'a b' 2>/dev/null", false),
                ("sort", true),
                ("ls", false),
                ("cat x", false),
                ("wc", true),
            ]
        );
    }

    #[test]
    fn sed_reads_only_when_it_prints() {
        for line in [
            "sed -n 1,60p src/a.rs",
            "sed -n '10,$p' a.rs b.rs",
            "sed -n -e 5p -e '7,9p' a",
            "sed -n '/^fn main/,/^}/p; 90q' a",
            "sed 1d a",
        ] {
            assert!(ro(line), "{line}");
        }
        for line in [
            "sed",
            "sed -n",
            "sed -i 1d a",
            "sed -n 1p -i a",
            "sed --in-place 1d a",
            "sed -n -f script a",
            "sed s/a/b/ a",
            "sed 's/a/b/w out' a",
            "sed '1w out' a",
            "sed '1e rm x' a",
            "sed -n '/a/w out/p' a",
            r"sed -n '/a\/w out/p' a",
            "sed -n '1p\nw out' a",
            "sed -n -e 1p -e 'w out' a",
        ] {
            assert!(!ro(line), "{line}");
        }
    }

    fn ro(line: &str) -> bool {
        split(line, Dialect::Posix).is_ok_and(|parts| parts.iter().all(|p| is_read_only(p)))
    }

    #[test]
    fn read_only_list() {
        assert!(ro("cd src && ls crates; ls; git ls-files | grep -i cli"));
        assert!(ro("cat a.txt | head -n 5 | wc -l"));
        assert!(ro("find . -name '*.rs' -type f"));
        assert!(ro(
            "git status --short && git diff HEAD~1 && git log --oneline -5"
        ));
        assert!(ro("git -C sub show HEAD:README.md"));
        assert!(ro("git --no-pager blame src/lib.rs"));
        assert!(ro("git branch --list && git branch -a"));
        assert!(ro("git rev-parse HEAD && git grep -n foo"));
        assert!(ro("rg -n TODO src"));
        assert!(ro("tree -a -L 2 --noreport src"));
        assert!(ro("echo done"));
        assert!(ro("TYPE file.txt"));
        assert!(
            split(
                "Get-ChildItem -Recurse | Select-String foo",
                Dialect::PowerShell
            )
            .unwrap()
            .iter()
            .all(|p| is_read_only(p))
        );

        assert!(!ro("find . -name x -delete"));
        assert!(!ro("find . -exec rm {} ;"));
        assert!(!ro("find . -execdir ls ;"));
        assert!(!ro("rg --pre ./evil foo"));
        assert!(!ro("rg --hostname-bin=./evil foo"));
        assert!(!ro("tree -o README.md"));
        assert!(!ro("tree -ao README.md"));
        assert!(!ro("tree -R -L 1 -H ."));
        assert!(!ro("tree --output=README.md"));
        assert!(!ro("git branch new-feature"));
        assert!(!ro("git branch -D main"));
        assert!(!ro("git diff --output=patch.diff"));
        assert!(!ro("git grep -Ovim foo"));
        assert!(!ro("git grep -nOvim foo"));
        assert!(!ro("git grep --open=vim foo"));
        assert!(!ro("git -c core.pager=evil log"));
        assert!(!ro("git commit -m x"));
        assert!(!ro("git push"));
        assert!(!ro("git"));
        assert!(!ro("ls && rm -rf target"));
        assert!(!ro("cargo test"));
        assert!(!ro("tee out.txt"));
    }
}
