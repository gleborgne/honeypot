//! Does a command run in the shell, or does the shell wait for one?

/// Answers for one shell, from any thread.
#[derive(Clone)]
pub struct Watch {
    #[cfg(windows)]
    shell: Option<u32>,
    #[cfg(unix)]
    shell: u32,
    #[cfg(unix)]
    pipe: std::sync::Arc<std::fs::File>,
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows {
    use alacritty_terminal::tty::Pty;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };

    use super::Watch;

    impl Watch {
        pub(crate) fn new(pty: &Pty) -> std::io::Result<Self> {
            Ok(Self {
                shell: pty.child_watcher().pid().map(Into::into),
            })
        }

        /// The shell started a program that did not end. What PowerShell does by itself (a loop,
        /// a wait) does not show.
        pub fn is_running(&self) -> bool {
            let shell = self.shell;
            shell.is_some_and(|shell| processes().iter().any(|p| p.parent == shell))
        }

        /// The shell, what it started, and so on.
        pub(crate) fn family(&self) -> Vec<u32> {
            let all = processes();
            let mut family: Vec<u32> = self.shell.into_iter().collect();
            let mut seen = 0;
            while let Some(&parent) = family.get(seen) {
                seen += 1;
                for process in &all {
                    if process.parent == parent && !family.contains(&process.id) {
                        family.push(process.id);
                    }
                }
            }
            family
        }
    }

    /// One of them still holds its folder.
    pub(crate) fn any_alive(family: &[u32]) -> bool {
        processes().iter().any(|p| family.contains(&p.id))
    }

    struct Process {
        id: u32,
        parent: u32,
    }

    fn processes() -> Vec<Process> {
        // SAFETY: no pointer is given; the handle is checked, then closed once.
        let list = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if list == INVALID_HANDLE_VALUE {
            return Vec::new();
        }
        // SAFETY: zeroed is a valid value for this plain C struct.
        let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        // SAFETY: `list` is open and `entry` says its own size.
        let mut more = unsafe { Process32FirstW(list, &mut entry) };
        let mut found = Vec::new();
        while more != 0 {
            found.push(Process {
                id: entry.th32ProcessID,
                parent: entry.th32ParentProcessID,
            });
            // SAFETY: as above.
            more = unsafe { Process32NextW(list, &mut entry) };
        }
        // SAFETY: we own the handle.
        unsafe { CloseHandle(list) };
        found
    }
}

#[cfg(unix)]
mod unix {
    use std::sync::Arc;

    use alacritty_terminal::tty::Pty;

    use super::Watch;

    impl Watch {
        pub(crate) fn new(pty: &Pty) -> std::io::Result<Self> {
            Ok(Self {
                shell: pty.child().id(),
                pipe: Arc::new(pty.file().try_clone()?),
            })
        }

        /// Another program than the shell has the keyboard.
        pub fn is_running(&self) -> bool {
            rustix::termios::tcgetpgrp(&*self.pipe)
                .is_ok_and(|group| group.as_raw_nonzero().get() as u32 != self.shell)
        }

        /// Nobody to wait for: a folder in use can be removed here.
        pub(crate) fn family(&self) -> Vec<u32> {
            Vec::new()
        }
    }

    pub(crate) fn any_alive(_family: &[u32]) -> bool {
        false
    }
}

#[cfg(unix)]
pub(crate) use unix::any_alive;
#[cfg(windows)]
pub(crate) use windows::any_alive;
