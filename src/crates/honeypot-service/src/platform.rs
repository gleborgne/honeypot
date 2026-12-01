//! Checks of the host system that HoneyPot reports but never changes.
//!
//! **Windows long paths.** Worktrees live deep in the data folder
//! (`<data>/projects/<p>/executions/<id>/worktrees/<repo>`), and build folders inside
//! them go deeper. HoneyPot's own file I/O and git calls handle paths past 260
//! characters, but the tools agents run (compilers, package managers…) only do when
//! Windows has `HKLM\SYSTEM\CurrentControlSet\Control\FileSystem\LongPathsEnabled = 1`
//! and the tool is long-path aware. The value is read (with `reg.exe`, no write); when
//! it is 0 or missing, the service status carries [`LONG_PATHS_DISABLED`].

use std::sync::OnceLock;

/// Warning code: Windows long paths are disabled.
pub const LONG_PATHS_DISABLED: &str = "long_paths_disabled";

/// Host warnings, as codes (clients translate them). Computed once.
pub fn warnings() -> &'static [&'static str] {
    static WARNINGS: OnceLock<Vec<&'static str>> = OnceLock::new();
    WARNINGS.get_or_init(|| {
        let mut out = Vec::new();
        if long_paths_enabled() == Some(false) {
            out.push(LONG_PATHS_DISABLED);
        }
        out
    })
}

/// `Some(true/false)` on Windows (missing value = `false`), `None` elsewhere or when
/// the registry cannot be read.
pub fn long_paths_enabled() -> Option<bool> {
    if !cfg!(windows) {
        return None;
    }
    let mut command = std::process::Command::new("reg");
    command.args([
        "query",
        r"HKLM\SYSTEM\CurrentControlSet\Control\FileSystem",
        "/v",
        "LongPathsEnabled",
    ]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let output = command.output().ok()?;
    if !output.status.success() {
        // `reg query` fails when the value does not exist: disabled.
        return Some(false);
    }
    Some(parse_reg_dword(&String::from_utf8_lossy(&output.stdout)) == Some(1))
}

/// Value of the `REG_DWORD` line of a `reg query` output.
fn parse_reg_dword(text: &str) -> Option<u32> {
    text.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        let (_name, kind, value) = (words.next()?, words.next()?, words.next()?);
        if kind != "REG_DWORD" {
            return None;
        }
        u32::from_str_radix(value.trim_start_matches("0x"), 16).ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_reg_output() {
        let on = "\r\nHKEY_LOCAL_MACHINE\\SYSTEM\\CurrentControlSet\\Control\\FileSystem\r\n    LongPathsEnabled    REG_DWORD    0x1\r\n\r\n";
        assert_eq!(parse_reg_dword(on), Some(1));
        assert_eq!(
            parse_reg_dword("    LongPathsEnabled    REG_DWORD    0x0"),
            Some(0)
        );
        assert_eq!(parse_reg_dword("garbage"), None);
    }

    #[test]
    fn detection_only_on_windows() {
        let detected = long_paths_enabled();
        if !cfg!(windows) {
            assert_eq!(detected, None);
        }
        // `warnings` agrees with the detection.
        assert_eq!(
            warnings().contains(&LONG_PATHS_DISABLED),
            detected == Some(false)
        );
    }
}
