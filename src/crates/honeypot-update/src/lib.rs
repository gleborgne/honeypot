//! The update of HoneyPot: which release to take ([`release`]), and its installation while the app
//! is closed ([`install`]).
//!
//! The releases are those of GitHub. The connection (HTTPS) says where a file comes from, and its
//! SHA-256, as GitHub gives it, says that it is whole. The releases are not signed.

pub mod install;
pub mod release;

use std::path::Path;

/// How this copy of HoneyPot was installed, when it can be updated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Package {
    /// By the Windows installer.
    WindowsSetup,
    /// By the `.deb`: only the person can install the next one, with their password.
    Deb,
}

impl Package {
    /// For the program at `exe`. `None`: built from the sources, or unpacked by hand.
    pub fn of(exe: &Path) -> Option<Self> {
        let folder = exe.parent()?;
        if cfg!(windows) {
            // The uninstaller of Inno Setup.
            let installed = folder.join("unins000.exe").is_file();
            return installed.then_some(Self::WindowsSetup);
        }
        let from_deb = cfg!(target_os = "linux")
            && folder == Path::new("/usr/lib/honeypot")
            && Path::new("/var/lib/dpkg/info/honeypot.list").is_file();
        from_deb.then_some(Self::Deb)
    }

    /// The name of its file in the release `version`.
    fn file_name(self, version: &str) -> String {
        match self {
            Self::WindowsSetup => format!("HoneyPot-{version}-windows-x64-setup.exe"),
            Self::Deb => format!("honeypot_{version}_amd64.deb"),
        }
    }
}
