//! Opens a worktree or a file in the user's IDE, a worktree in a terminal, and a ticket link in
//! the browser.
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

/// Opens `dir` in the user's IDE.
pub fn open_in_ide(dir: &str) -> Result<(), String> {
    exists(dir)?;
    let (program, args) = chosen_ide(dir);
    spawn(&program, &args, None)
}

/// Opens the file `path` of `dir` in the user's IDE. Without one, shows it in its folder: the
/// program the system would choose could run it.
pub fn open_file_in_ide(dir: &str, path: &str) -> Result<(), String> {
    let file: PathBuf = Path::new(dir).join(path).components().collect();
    let name = file.display().to_string();
    if !file.is_file() {
        return Err(format!("{name}: not found"));
    }
    if has_ide() {
        let (program, args) = chosen_ide(&name);
        return spawn(&program, &args, None);
    }
    show_in_folder(&file)
}

fn ide_settings() -> [Option<String>; 3] {
    ["HONEYPOT_IDE", "VISUAL", "EDITOR"].map(|name| std::env::var(name).ok())
}

fn has_ide() -> bool {
    let set = |v: &Option<String>| v.as_deref().is_some_and(|v| !v.trim().is_empty());
    ide_settings().iter().any(set) || on_path("code").is_some()
}

fn chosen_ide(target: &str) -> (String, Vec<String>) {
    let [configured, visual, editor] = ide_settings();
    let (program, args) = ide_command(
        target,
        configured.as_deref(),
        visual.as_deref(),
        editor.as_deref(),
        on_path("code").is_some(),
    );
    // On Windows `code` is a `.cmd` script. Started by its full path, not through `cmd /C`: a
    // file named `a&b.ts` would else end the command and start another.
    let program = on_path(&program).map_or(program, |found| found.display().to_string());
    (program, args)
}

#[cfg(windows)]
fn show_in_folder(file: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    if crate::quiet::skips_opening(&file.display().to_string()) {
        return Ok(());
    }
    Command::new("explorer")
        // The file explorer has its own way to read quotes.
        .raw_arg(format!("/select,\"{}\"", file.display()))
        .spawn()
        .map(drop)
        .map_err(|e| format!("explorer: {e}"))
}

#[cfg(not(windows))]
fn show_in_folder(file: &Path) -> Result<(), String> {
    let folder = file.parent().unwrap_or(file).display().to_string();
    let program = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    spawn(program, &[folder], None)
}

/// Opens a terminal in `dir`.
pub fn open_terminal(dir: &str) -> Result<(), String> {
    exists(dir)?;
    crate::editor::open_terminal(dir)
}

/// Opens a terminal in the folder `folder` of `dir` (`/` between names, empty for `dir` itself).
pub fn open_terminal_in(dir: &str, folder: &str) -> Result<(), String> {
    let path: PathBuf = Path::new(dir).join(folder).components().collect();
    open_terminal(&path.display().to_string())
}

/// Opens a file or a folder with the program the system chooses.
pub fn open_with_system(path: &Path, cx: &gpui_kit::App) {
    if !crate::quiet::skips_opening(&path.display().to_string()) {
        cx.open_with_system(path);
    }
}

/// Asks Windows, through its elevation prompt, to let the phones of the home network reach
/// `program` on `port`. Nothing is added when the person refuses the prompt.
pub fn allow_in_firewall(program: &Path, port: u16) -> Result<(), String> {
    let script = firewall_script(&program.display().to_string(), port);
    spawn(
        "powershell",
        &[
            "-NoProfile".into(),
            "-NonInteractive".into(),
            "-Command".into(),
            script,
        ],
        None,
    )
}

/// The PowerShell that runs `netsh` elevated: one inbound rule, for this program and this port,
/// on private networks and from the local network only.
fn firewall_script(program: &str, port: u16) -> String {
    let netsh = format!(
        "advfirewall firewall add rule name=\"HoneyPot phones (Wi-Fi)\" dir=in action=allow \
         program=\"{program}\" protocol=TCP localport={port} profile=private \
         remoteip=localsubnet"
    );
    // In a single-quoted PowerShell string, a quote of any kind is doubled.
    let mut quoted = String::with_capacity(netsh.len());
    for letter in netsh.chars() {
        quoted.push(letter);
        if matches!(
            letter,
            '\'' | '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{201b}'
        ) {
            quoted.push(letter);
        }
    }
    format!("Start-Process netsh.exe -Verb RunAs -WindowStyle Hidden -ArgumentList '{quoted}'")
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

/// Where `name` (or `name.exe` / `name.cmd` on Windows) is in the directories of the `PATH`.
fn on_path(name: &str) -> Option<PathBuf> {
    if Path::new(name).components().count() > 1 {
        return None;
    }
    let names: Vec<String> = if cfg!(windows) && Path::new(name).extension().is_none() {
        vec![format!("{name}.exe"), format!("{name}.cmd")]
    } else {
        vec![name.to_owned()]
    };
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .flat_map(|dir| names.iter().map(move |n| dir.join(n)))
        .find(|file| file.is_file())
}

fn spawn(program: &str, args: &[String], dir: Option<&Path>) -> Result<(), String> {
    if crate::quiet::skips_opening(&args.join(" ")) {
        return Ok(());
    }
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
        // No console window flashing for `cmd` itself (`start` opens the visible one), nor for a
        // script.
        if ["cmd", "rundll32", "powershell"].contains(&program) || program.ends_with(".cmd") {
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
    fn a_terminal_in_a_missing_folder_is_a_short_error() {
        let error = open_terminal_in("/no/such/dir", "src/app").unwrap_err();
        assert!(error.ends_with("app: not found"), "{error}");
    }

    #[test]
    fn a_missing_file_is_a_short_error() {
        let error = open_file_in_ide("/no/such/dir", "src/a.rs").unwrap_err();
        assert!(error.contains("not found"), "{error}");
    }

    #[test]
    fn the_firewall_rule_is_for_one_program_on_private_networks() {
        let script = firewall_script(r"C:\Users\O'Brien\HoneyPot\honeypot.exe", 7422);
        assert!(script.starts_with("Start-Process netsh.exe -Verb RunAs "));
        assert!(script.contains(r#"program="C:\Users\O''Brien\HoneyPot\honeypot.exe""#));
        for part in [
            "dir=in action=allow",
            "protocol=TCP localport=7422",
            "profile=private remoteip=localsubnet",
        ] {
            assert!(script.contains(part), "{script}");
        }
    }

    #[test]
    fn a_program_is_looked_for_by_name_only() {
        assert_eq!(on_path("no-such-honeypot-program"), None);
        assert_eq!(on_path("dir/program"), None);
    }

    #[test]
    fn a_missing_directory_is_a_short_error() {
        let error = open_terminal("/no/such/honeypot/dir").unwrap_err();
        assert!(error.contains("not found"), "{error}");
    }
}
