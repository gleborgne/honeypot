//! Which shell opens: the one people have in their own terminal.

use alacritty_terminal::tty::Shell;

/// PowerShell 7 when it is installed, else the one of Windows.
#[cfg(windows)]
pub(crate) fn shell() -> Option<Shell> {
    let of_windows = || {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        format!(r"{root}\System32\WindowsPowerShell\v1.0\powershell.exe").into()
    };
    let program: std::path::PathBuf =
        honeypot_process::find_program("pwsh").unwrap_or_else(of_windows);
    // The program starts the command line as it is: a path with a space needs its quotes.
    let program = format!("\"{}\"", program.display());
    Some(Shell::new(program, vec!["-NoLogo".into()]))
}

/// The shell of the account.
#[cfg(not(windows))]
pub(crate) fn shell() -> Option<Shell> {
    None
}

/// Lets Ctrl+C stop the commands of the shells started from now on. A program may be started with
/// "ignore Ctrl+C", and all it starts then ignores it too: the app, then its terminals.
#[cfg(windows)]
#[allow(unsafe_code)]
pub(crate) fn hear_interrupts() {
    // SAFETY: no handler is given: it only puts back the usual answer to Ctrl+C.
    unsafe { windows_sys::Win32::System::Console::SetConsoleCtrlHandler(None, 0) };
}

#[cfg(not(windows))]
pub(crate) fn hear_interrupts() {}
