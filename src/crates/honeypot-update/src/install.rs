//! Installs a downloaded release while the app is closed.
//!
//! The app cannot replace its own file while it runs. It copies `honeypot` out of its folder,
//! starts that copy (`honeypot apply-update`), and ends. The copy waits for that end, runs the
//! installer, and opens the app again: the new one, or the old one when the installer failed.
//!
//! `attempt.json` says which version was wanted. The app that opens compares it with its own.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

const ATTEMPT: &str = "attempt.json";
const LOG: &str = "install.log";
/// Longest wait for the end of the app, then for its files to be free.
const END_OF_APP: Duration = Duration::from_secs(60);
const FREE_FILES: Duration = Duration::from_secs(20);

/// What the copy of `honeypot` has to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Order {
    /// The updates folder.
    pub folder: PathBuf,
    pub installer: PathBuf,
    /// Checked just before the installer runs.
    pub sha256: String,
    /// The app to open again.
    pub app: PathBuf,
    /// The process of the app.
    pub wait: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Attempt {
    from: String,
    to: String,
    /// Why it stopped, as the system says it.
    #[serde(default)]
    problem: Option<String>,
}

/// How the last update ended, as the app that opens sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Updated {
        from: String,
    },
    Failed {
        wanted: String,
        /// The words of the system, and the end of the log of the installer.
        detail: String,
    },
}

/// Notes that the version `to` is wanted: the next start tells how it went.
pub fn note_attempt(folder: &Path, from: &str, to: &str) -> io::Result<()> {
    write(
        folder,
        &Attempt {
            from: from.to_owned(),
            to: to.to_owned(),
            problem: None,
        },
    )
}

fn write(folder: &Path, attempt: &Attempt) -> io::Result<()> {
    std::fs::create_dir_all(folder)?;
    std::fs::write(folder.join(ATTEMPT), serde_json::to_vec_pretty(attempt)?)
}

fn read(folder: &Path) -> Option<Attempt> {
    let bytes = std::fs::read(folder.join(ATTEMPT)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// How the attempt before this start ended, told once. `current`: the version that starts.
pub fn take_outcome(folder: &Path, current: &str) -> Option<Outcome> {
    let attempt = read(folder);
    let _ = std::fs::remove_file(folder.join(ATTEMPT));
    let attempt = attempt?;
    if attempt.to == current {
        return Some(Outcome::Updated { from: attempt.from });
    }
    let mut detail = attempt.problem.unwrap_or_default();
    if let Some(end) = end_of_log(&folder.join(LOG)) {
        if !detail.is_empty() {
            detail.push_str("\n\n");
        }
        detail.push_str(&end);
    }
    Some(Outcome::Failed {
        wanted: attempt.to,
        detail,
    })
}

fn end_of_log(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let end = &lines[lines.len().saturating_sub(12)..];
    (!end.is_empty()).then(|| end.join("\n"))
}

/// Starts the copy of `honeypot` (`program`) that will install the release. The app then ends.
pub fn start(order: &Order, program: &Path) -> io::Result<()> {
    let _ = std::fs::remove_file(order.folder.join(LOG));
    let copy = copy_out(program, &order.folder)?;
    let mut command = Command::new(copy);
    command
        .arg("apply-update")
        .arg("--folder")
        .arg(&order.folder)
        .arg("--installer")
        .arg(&order.installer)
        .args(["--sha256", &order.sha256])
        .arg("--app")
        .arg(&order.app)
        .args(["--wait", &order.wait.to_string()])
        // Not the folder the installer writes in.
        .current_dir(&order.folder);
    alone(&mut command);
    command.spawn().map(drop)
}

/// A copy of `program` in `folder`: the one of the last update may still be ending.
fn copy_out(program: &Path, folder: &Path) -> io::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    let end = std::env::consts::EXE_SUFFIX;
    let mut last = io::Error::other("no name left");
    for name in ["honeypot-updater", "honeypot-updater-2"] {
        let copy = folder.join(format!("{name}{end}"));
        match std::fs::copy(program, &copy) {
            Ok(_) => return Ok(copy),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// Without a console window, and without the pipes of the app.
fn alone(command: &mut Command) {
    use std::process::Stdio;
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
}

/// The work of the copy: waits for the end of the app, installs, opens the app again. The app is
/// opened whatever happens.
pub fn apply(order: &Order) -> Result<(), String> {
    let result = install(order);
    if let Err(problem) = &result
        && let Some(mut attempt) = read(&order.folder)
    {
        attempt.problem = Some(problem.clone());
        let _ = write(&order.folder, &attempt);
    }
    let mut app = Command::new(&order.app);
    if let Some(folder) = order.app.parent() {
        app.current_dir(folder);
    }
    alone(&mut app);
    let opened = app.spawn().map(drop).map_err(|e| e.to_string());
    result.and(opened)
}

fn install(order: &Order) -> Result<(), String> {
    if !wait_for_end(order.wait, END_OF_APP) {
        return Err("HoneyPot did not close".into());
    }
    if let Some(folder) = order.app.parent() {
        wait_for_files(folder, FREE_FILES)?;
    }
    let found = honeypot_download::sha256(&order.installer).map_err(|e| e.to_string())?;
    if found != order.sha256 {
        let _ = std::fs::remove_file(&order.installer);
        return Err("the downloaded file changed".into());
    }
    let mut log = std::ffi::OsString::from("/LOG=");
    log.push(order.folder.join(LOG));
    // Inno Setup: its progress only, no question.
    let status = Command::new(&order.installer)
        .args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART"])
        .arg(log)
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("the installer stopped: {status}"))
    }
}

/// Waits until the programs of `folder` can be replaced: a terminal may still run one.
fn wait_for_files(folder: &Path, longest: Duration) -> Result<(), String> {
    let deadline = Instant::now() + longest;
    for name in ["honeypot-desktop", "honeypot", "honeypot-listener"] {
        let path = folder.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        while path.is_file()
            && let Err(e) = std::fs::OpenOptions::new().write(true).open(&path)
        {
            if Instant::now() > deadline {
                return Err(format!("{}: {e}", path.display()));
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
    Ok(())
}

/// `true` once the process is gone.
#[cfg(windows)]
#[allow(unsafe_code)]
fn wait_for_end(process: u32, longest: Duration) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    // SAFETY: plain calls; the handle is closed once, and only when it was opened.
    unsafe {
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, process);
        if handle.is_null() {
            // Already gone.
            return true;
        }
        let ended = WaitForSingleObject(handle, longest.as_millis() as u32) == WAIT_OBJECT_0;
        CloseHandle(handle);
        ended
    }
}

/// There is no installer to run elsewhere.
#[cfg(not(windows))]
fn wait_for_end(_process: u32, _longest: Duration) -> bool {
    false
}

/// Linux: a package put another program in the place of this one, which still runs.
pub fn is_replaced() -> bool {
    cfg!(target_os = "linux")
        && std::fs::read_link("/proc/self/exe")
            .is_ok_and(|exe| exe.to_string_lossy().ends_with(" (deleted)"))
}

/// Linux: opens `app` once this program is gone.
pub fn open_after_this(app: &Path) -> io::Result<()> {
    let mut command = Command::new("/bin/sh");
    command
        .args([
            "-c",
            "while kill -0 \"$1\" 2>/dev/null; do sleep 0.2; done; exec \"$2\"",
            "sh",
        ])
        .arg(std::process::id().to_string())
        .arg(app);
    alone(&mut command);
    command.spawn().map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_start_tells_how_it_went_once() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("updates");
        assert_eq!(take_outcome(&folder, "0.3.0"), None);
        note_attempt(&folder, "0.2.0", "0.3.0").unwrap();
        let updated = Outcome::Updated {
            from: "0.2.0".into(),
        };
        assert_eq!(take_outcome(&folder, "0.3.0"), Some(updated));
        assert_eq!(take_outcome(&folder, "0.3.0"), None);

        note_attempt(&folder, "0.2.0", "0.3.0").unwrap();
        std::fs::write(folder.join(LOG), "one\n\ntwo\n").unwrap();
        let failed = Outcome::Failed {
            wanted: "0.3.0".into(),
            detail: "one\ntwo".into(),
        };
        assert_eq!(take_outcome(&folder, "0.2.0"), Some(failed));
    }

    #[cfg(windows)]
    #[test]
    fn a_changed_file_is_not_run_and_the_app_opens_again() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("updates");
        note_attempt(&folder, "0.2.0", "0.3.0").unwrap();
        let installer = folder.join("setup.exe");
        std::fs::write(&installer, "other").unwrap();
        let opened = dir.path().join("opened.txt");
        let app = dir.path().join("app.cmd");
        std::fs::write(&app, format!("@echo yes> \"{}\"\r\n", opened.display())).unwrap();
        // A process that is gone.
        let mut gone = Command::new("cmd").args(["/c", "exit"]).spawn().unwrap();
        gone.wait().unwrap();
        let order = Order {
            folder: folder.clone(),
            installer: installer.clone(),
            sha256: "abc".into(),
            app,
            wait: gone.id(),
        };
        assert!(apply(&order).is_err());
        assert!(!installer.exists());
        let Some(Outcome::Failed { detail, .. }) = take_outcome(&folder, "0.2.0") else {
            panic!("it failed");
        };
        assert!(detail.contains("changed"), "{detail}");
        let deadline = Instant::now() + Duration::from_secs(20);
        while !opened.exists() {
            assert!(Instant::now() < deadline, "the app opens again");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}
