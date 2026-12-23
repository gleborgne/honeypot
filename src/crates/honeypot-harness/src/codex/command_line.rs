//! The command line a shell runs, taken out of the way Codex starts that shell.
//!
//! Codex says `"C:\\…\\pwsh.exe" -Command 'git status'`: the words of a process, quoted as a
//! POSIX shell would. The permission policy and the screens want `git status`.

/// The tool name and the command. A shell that is not known, or started in another way, keeps
/// the whole line: the policy then asks rather than misread it.
pub(super) fn unwrap(line: &str) -> (&'static str, String) {
    let Some(words) = words(line) else {
        return ("Bash", line.to_owned());
    };
    let Some((program, args)) = words.split_first() else {
        return ("Bash", line.to_owned());
    };
    let program = program.rsplit(['/', '\\']).next().unwrap_or(program);
    let program = program.to_ascii_lowercase();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match (program.trim_end_matches(".exe"), args.as_slice()) {
        ("pwsh" | "powershell", [flags @ .., "-Command" | "-c", command])
            if flags
                .iter()
                .all(|flag| matches!(*flag, "-NoProfile" | "-NoLogo" | "-NonInteractive")) =>
        {
            ("PowerShell", (*command).to_owned())
        }
        ("bash" | "zsh" | "sh", ["-c" | "-lc", command]) => ("Bash", (*command).to_owned()),
        _ => ("Bash", line.to_owned()),
    }
}

/// The words of a line quoted for a POSIX shell; `None` when a quote is not closed.
fn words(line: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            c if c.is_ascii_whitespace() => words.extend(word.take()),
            '\'' => {
                let word = word.get_or_insert_default();
                loop {
                    match chars.next()? {
                        '\'' => break,
                        c => word.push(c),
                    }
                }
            }
            '"' => {
                let word = word.get_or_insert_default();
                loop {
                    match chars.next()? {
                        '"' => break,
                        '\\' => match chars.next()? {
                            c @ ('"' | '\\' | '$' | '`') => word.push(c),
                            '\n' => {}
                            c => word.extend(['\\', c]),
                        },
                        c => word.push(c),
                    }
                }
            }
            '\\' => word.get_or_insert_default().push(chars.next()?),
            c => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    Some(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_leaves_its_shell() {
        for (line, tool, command) in [
            (
                r#""C:\\Program Files\\PowerShell\\7\\pwsh.exe" -Command 'git init; echo done'"#,
                "PowerShell",
                "git init; echo done",
            ),
            (
                r#"powershell.exe -NoProfile -Command "echo \"a b\" \$x""#,
                "PowerShell",
                r#"echo "a b" $x"#,
            ),
            (r#"/bin/zsh -lc 'echo '\''hi'\'''"#, "Bash", "echo 'hi'"),
            ("bash -lc ls", "Bash", "ls"),
        ] {
            assert_eq!(unwrap(line), (tool, command.to_owned()), "{line}");
        }
    }

    #[test]
    fn what_is_not_understood_stays_whole() {
        for line in [
            "cmd.exe /c 'del a.txt'",
            "bash -lc ls extra",
            "bash -x -c ls",
            "pwsh -EncodedCommand AAAA",
            "pwsh -File run.ps1 -Command ls",
            "bash -lc 'ls",
            "git status",
            "",
        ] {
            assert_eq!(unwrap(line), ("Bash", line.to_owned()));
        }
    }
}
