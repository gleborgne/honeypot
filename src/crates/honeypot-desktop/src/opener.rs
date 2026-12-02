//! Opens a worktree in the user's IDE or in a terminal, and a ticket link in the browser.
//!
//! The service runs on this machine, so the directories it reports are local. Nothing waits for
//! the program it starts; the error is a short reason for the banner.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The program and arguments that open the directory `dir` in an IDE: `$HONEYPOT_IDE`, then
/// `$VISUAL` / `$EDITOR`, then VS Code when it is on the `PATH`, else the file manager.
pub fn ide_command(
    dir: &str,
    configured: Option<&str>,
    visual: Option<&str>,
    editor: Option<&str>,
    has_code: bool,
) -> (String, Vec<String>) {
    let custom = [configured, visual, editor]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|v| !v.is_empty());
    if custom.is_none() && has_code {
        return ("code".into(), vec![dir.to_owned()]);
    }
    crate::editor::command_for(dir, custom, None)
}

/// The program, arguments and working directory that open a terminal in `dir`.
pub fn terminal_command(dir: &str, has_wt: bool) -> (String, Vec<String>) {
    if cfg!(windows) {
        if has_wt {
            ("wt".into(), vec!["-d".into(), dir.to_owned()])
        } else {
            // `start` takes the first quoted argument as a window title: give it an empty one.
            (
                "cmd".into(),
                vec![
                    "/C".into(),
                    "start".into(),
                    String::new(),
                    "/D".into(),
                    dir.to_owned(),
                    "cmd".into(),
                ],
            )
        }
    } else if cfg!(target_os = "macos") {
        (
            "open".into(),
            vec!["-a".into(), "Terminal".into(), dir.to_owned()],
        )
    } else {
        ("x-terminal-emulator".into(), Vec::new())
    }
}

/// Opens `dir` in the user's IDE.
pub fn open_in_ide(dir: &str) -> Result<(), String> {
    exists(dir)?;
    let configured = std::env::var("HONEYPOT_IDE").ok();
    let visual = std::env::var("VISUAL").ok();
    let editor = std::env::var("EDITOR").ok();
    let has_code = on_path("code");
    let (program, args) = ide_command(
        dir,
        configured.as_deref(),
        visual.as_deref(),
        editor.as_deref(),
        has_code,
    );
    // On Windows `code` is a `.cmd` script: run it through `cmd`.
    if cfg!(windows) && program == "code" {
        let mut all = vec!["/C".to_owned(), "code".to_owned()];
        all.extend(args);
        return spawn("cmd", &all, None);
    }
    spawn(&program, &args, None)
}

/// Opens a terminal in `dir`.
pub fn open_terminal(dir: &str) -> Result<(), String> {
    exists(dir)?;
    let (program, args) = terminal_command(dir, on_path("wt"));
    spawn(&program, &args, Some(Path::new(dir)))
}

/// Opens a web link in the browser.
pub fn open_url(url: &str) -> Result<(), String> {
    if cfg!(windows) {
        // Not through `cmd`: `&` in a URL would split the command.
        spawn(
            "rundll32",
            &["url.dll,FileProtocolHandler".into(), url.to_owned()],
            None,
        )
    } else if cfg!(target_os = "macos") {
        spawn("open", &[url.to_owned()], None)
    } else {
        spawn("xdg-open", &[url.to_owned()], None)
    }
}

fn exists(dir: &str) -> Result<(), String> {
    if Path::new(dir).is_dir() {
        Ok(())
    } else {
        Err(format!("{dir}: not found"))
    }
}

/// `name` (or `name.exe` / `name.cmd` on Windows) is in a directory of the `PATH`.
fn on_path(name: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    let names: Vec<String> = if cfg!(windows) {
        vec![format!("{name}.exe"), format!("{name}.cmd")]
    } else {
        vec![name.to_owned()]
    };
    std::env::split_paths(&path).any(|dir: PathBuf| names.iter().any(|n| dir.join(n).is_file()))
}

fn spawn(program: &str, args: &[String], dir: Option<&Path>) -> Result<(), String> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(dir) = dir {
        command.current_dir(dir);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // No console window flashing for `cmd` itself (`start` opens the visible one).
        if program == "cmd" || program == "rundll32" {
            command.creation_flags(0x0800_0000);
        }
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
    fn the_ide_is_the_configured_one_then_vs_code_then_the_file_manager() {
        let (program, args) = ide_command("/w", Some("idea"), Some("vim"), None, true);
        assert_eq!((program.as_str(), args), ("idea", vec!["/w".to_owned()]));
        let (program, _) = ide_command("/w", None, Some("zed --new"), None, true);
        assert_eq!(program, "zed");
        let (program, args) = ide_command("/w", None, None, None, true);
        assert_eq!((program.as_str(), args), ("code", vec!["/w".to_owned()]));
        let (program, _) = ide_command("/w", None, None, None, false);
        assert!(["cmd", "open", "xdg-open"].contains(&program.as_str()));
    }

    #[test]
    fn the_terminal_opens_in_the_worktree() {
        let (program, args) = terminal_command("/w", true);
        if cfg!(windows) {
            assert_eq!(program, "wt");
            assert_eq!(args, ["-d", "/w"]);
            let (_, args) = terminal_command("/w", false);
            assert!(args.contains(&"/w".to_owned()));
        } else {
            assert!(!program.is_empty());
        }
    }

    #[test]
    fn a_missing_directory_is_a_short_error() {
        let error = open_terminal("/no/such/honeypot/dir").unwrap_err();
        assert!(error.contains("not found"), "{error}");
    }
}
