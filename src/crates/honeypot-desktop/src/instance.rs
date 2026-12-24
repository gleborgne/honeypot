//! One app at a time. The app may run without a window (closed to the tray, or started with the
//! session): opening it again must show the one that runs, not start a second one with its own
//! tray icon.
//!
//! "The same app" is the same program with the same data folder: a development build next to the
//! installed app, or a check with a throwaway data folder, is another one.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::time::Duration;

use gpui_kit::App;

/// How often the running app looks whether it was opened again.
const LOOK_EVERY: Duration = Duration::from_millis(100);

/// The place of the running app, kept until the process ends.
pub struct Instance(system::Place);

/// Takes the place, or `None` when the app already runs: this process has nothing left to do.
/// `show` asks the running app to come forward.
pub fn claim(show: bool) -> Option<Instance> {
    let exe = std::env::current_exe().unwrap_or_default();
    let data = crate::service_process::data_layout();
    let data = data.as_ref().map_or(Path::new(""), |l| l.root());
    claim_named(&name(&exe, data), show)
}

fn name(exe: &Path, data: &Path) -> String {
    let mut hash = DefaultHasher::new();
    (exe, data).hash(&mut hash);
    format!("{:016x}", hash.finish())
}

fn claim_named(name: &str, show: bool) -> Option<Instance> {
    system::claim(name, show).map(Instance)
}

impl Instance {
    /// Calls `show` each time the app is opened again.
    pub fn on_opened_again(self, show: impl Fn(&mut App) + 'static, cx: &mut App) {
        cx.spawn(async move |cx| {
            loop {
                cx.background_executor().timer(LOOK_EVERY).await;
                if self.0.asked() {
                    cx.update(&show);
                }
            }
        })
        .detach();
    }
}

/// A named event of the session: it exists while the app runs, and is set to ask for the window.
#[cfg(windows)]
mod system {
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0,
    };
    use windows_sys::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};
    use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};

    /// `None`: the system gave no event. The app runs all the same, on its own.
    pub struct Place(Option<HANDLE>);

    pub fn claim(name: &str, show: bool) -> Option<Place> {
        let name = crate::identity::wide(&format!(r"Local\HoneyPot.Desktop.Show.{name}"));
        // SAFETY: `name` is a NUL-terminated UTF-16 string that outlives the call, null security
        // attributes are allowed, and `event` is closed once: here, or when the place is dropped.
        unsafe {
            let event = CreateEventW(std::ptr::null(), 0, 0, name.as_ptr());
            if event.is_null() {
                return Some(Place(None));
            }
            if GetLastError() != ERROR_ALREADY_EXISTS {
                return Some(Place(Some(event)));
            }
            if show {
                // The person just opened this process: only it can let the other come forward.
                AllowSetForegroundWindow(ASFW_ANY);
                SetEvent(event);
            }
            CloseHandle(event);
        }
        None
    }

    impl Place {
        /// Whether the app was opened again since the last call.
        pub fn asked(&self) -> bool {
            // SAFETY: the handle is open as long as `self` lives. No wait: 0 ms.
            self.0
                .is_some_and(|event| unsafe { WaitForSingleObject(event, 0) } == WAIT_OBJECT_0)
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            if let Some(event) = self.0 {
                // SAFETY: opened by `claim`, closed only here.
                unsafe { CloseHandle(event) };
            }
        }
    }
}

/// A socket of the session: it answers while the app runs, and a byte asks for the window.
#[cfg(unix)]
mod system {
    use std::io::{Read, Write};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::PathBuf;
    use std::time::Duration;

    /// `None`: no socket could be made. The app runs all the same, on its own.
    pub struct Place(Option<UnixListener>);

    fn path(name: &str) -> Option<PathBuf> {
        let session = std::env::var_os("XDG_RUNTIME_DIR").filter(|dir| !dir.is_empty());
        let folder = session.map(PathBuf::from).or_else(|| {
            crate::service_process::data_layout().map(|layout| layout.root().to_owned())
        })?;
        std::fs::create_dir_all(&folder).ok()?;
        Some(folder.join(format!("honeypot-{name}.sock")))
    }

    pub fn claim(name: &str, show: bool) -> Option<Place> {
        let Some(path) = path(name) else {
            return Some(Place(None));
        };
        if let Ok(mut running) = UnixStream::connect(&path) {
            if show {
                let _ = running.write_all(b"s");
            }
            return None;
        }
        // Nobody answers: the file is what a stopped app left.
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).ok();
        Some(Place(listener.filter(|l| l.set_nonblocking(true).is_ok())))
    }

    impl Place {
        /// Whether the app was opened again since the last call.
        pub fn asked(&self) -> bool {
            let mut asked = false;
            while let Some(Ok((mut call, _))) = self.0.as_ref().map(|l| l.accept()) {
                let _ = call.set_nonblocking(false);
                let _ = call.set_read_timeout(Some(Duration::from_millis(50)));
                asked |= matches!(call.read(&mut [0]), Ok(1));
            }
            asked
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{claim_named, name};
    use std::path::Path;

    #[test]
    fn opened_again_the_app_that_runs_is_asked_once() {
        let name = format!("test-{}", std::process::id());
        let first = claim_named(&name, true).expect("nothing runs yet");
        assert!(!first.0.asked());
        // Started with the session while it runs: nothing to show.
        assert!(claim_named(&name, false).is_none());
        assert!(!first.0.asked());
        assert!(claim_named(&name, true).is_none());
        assert!(first.0.asked());
        assert!(!first.0.asked());
        drop(first);
        assert!(claim_named(&name, true).is_some());
    }

    #[test]
    fn another_program_or_another_data_folder_is_another_app() {
        let installed = name(Path::new("a/app"), Path::new("data"));
        assert_eq!(installed, name(Path::new("a/app"), Path::new("data")));
        assert_ne!(installed, name(Path::new("b/app"), Path::new("data")));
        assert_ne!(installed, name(Path::new("a/app"), Path::new("other")));
    }
}
