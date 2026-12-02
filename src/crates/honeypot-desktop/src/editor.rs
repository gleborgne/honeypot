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

#[cfg(test)]
mod tests {
    use super::*;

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
