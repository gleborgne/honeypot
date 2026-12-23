//! Opens a file in the user's own editor (the Agents screen edits YAML there, not in the app).
//!
//! The service runs on this machine, so the path it reports is a local path. `$VISUAL` then
//! `$EDITOR` win when set (they may carry arguments: `code --wait`); otherwise the system opens
//! the file with the program associated to its type.

use std::process::{Command, Stdio};

/// The program and arguments that open `path`, without running anything.
pub fn command_for(
    path: &str,
    visual: Option<&str>,
    editor: Option<&str>,
) -> (String, Vec<String>) {
    let custom = [visual, editor]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|v| !v.is_empty());
    if let Some(custom) = custom {
        let mut words = custom.split_whitespace().map(str::to_owned);
        let program = words.next().unwrap_or_default();
        let mut args: Vec<String> = words.collect();
        args.push(path.to_owned());
        return (program, args);
    }
    if cfg!(windows) {
        // `start` takes the first quoted argument as a window title: give it an empty one.
        (
            "cmd".into(),
            vec!["/C".into(), "start".into(), String::new(), path.to_owned()],
        )
    } else if cfg!(target_os = "macos") {
        ("open".into(), vec![path.to_owned()])
    } else {
        ("xdg-open".into(), vec![path.to_owned()])
    }
}

/// Opens `path` in the user's editor without waiting for it. The error is a short reason.
pub fn open(path: &str) -> Result<(), String> {
    if crate::quiet::skips_opening(path) {
        return Ok(());
    }
    let visual = std::env::var("VISUAL").ok();
    let editor = std::env::var("EDITOR").ok();
    let (program, args) = command_for(path, visual.as_deref(), editor.as_deref());
    let mut command = Command::new(&program);
    command
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // No console window flashing for `cmd` or a console editor launcher.
        command.creation_flags(0x0800_0000);
    }
    command
        .spawn()
        .map(drop)
        .map_err(|e| format!("{program}: {e}"))
}

/// Opens the folder `dir` in the user's IDE: `$VISUAL` / `$EDITOR` when set, else the system
/// opens the folder (the file explorer).
pub fn open_folder(dir: &str) -> Result<(), String> {
    open(dir)
}

/// Programs that open a terminal in `dir`, best first, without running anything. A candidate
/// is `(program, arguments, directory to start it in)`.
pub fn terminal_candidates(dir: &str) -> Vec<(String, Vec<String>, Option<String>)> {
    let own = |words: &[&str]| words.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
    if cfg!(windows) {
        vec![
            ("wt".into(), own(&["-d", dir]), None),
            (
                "cmd".into(),
                own(&["/C", "start", "", "/D", dir, "cmd"]),
                None,
            ),
        ]
    } else if cfg!(target_os = "macos") {
        vec![("open".into(), own(&["-a", "Terminal", dir]), None)]
    } else {
        vec![
            ("x-terminal-emulator".into(), vec![], Some(dir.to_owned())),
            ("gnome-terminal".into(), vec![], Some(dir.to_owned())),
            ("konsole".into(), vec![], Some(dir.to_owned())),
        ]
    }
}

/// Opens a terminal in `dir` without waiting for it. The error is a short reason.
pub fn open_terminal(dir: &str) -> Result<(), String> {
    if crate::quiet::skips_opening(dir) {
        return Ok(());
    }
    let mut last = String::from("no terminal found");
    for (program, args, cwd) in terminal_candidates(dir) {
        let mut command = Command::new(&program);
        command
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if let Some(cwd) = &cwd {
            command.current_dir(cwd);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        match command.spawn() {
            Ok(_) => return Ok(()),
            Err(e) => last = format!("{program}: {e}"),
        }
    }
    Err(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_terminal_is_started_in_the_folder() {
        let candidates = terminal_candidates("C:/work/tree");
        assert!(!candidates.is_empty());
        assert!(candidates.iter().all(|(_, args, cwd)| {
            args.iter().any(|a| a == "C:/work/tree") || cwd.as_deref() == Some("C:/work/tree")
        }));
    }

    #[test]
    fn visual_wins_over_editor_and_keeps_its_arguments() {
        let (program, args) = command_for("a.yaml", Some("code --wait"), Some("vim"));
        assert_eq!(program, "code");
        assert_eq!(args, vec!["--wait", "a.yaml"]);
        let (program, _) = command_for("a.yaml", Some("  "), Some("vim"));
        assert_eq!(program, "vim");
    }

    #[test]
    fn without_an_editor_the_system_opens_the_file() {
        let (program, args) = command_for("a.yaml", None, None);
        assert!(["cmd", "open", "xdg-open"].contains(&program.as_str()));
        assert_eq!(args.last().map(String::as_str), Some("a.yaml"));
    }
}
