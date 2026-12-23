//! A pretend GitHub or Azure DevOps for the tests: a repository whose remote *reads* as the
//! real site while the pushes go to a bare repository of the temporary folder, and a stand-in
//! for `gh` / `az`. Also used by the tests of the service.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use honeypot_workspace::git_host::CliGitHost;
use tempfile::TempDir;

/// The stand-in, compiled once per test program.
fn stand_in() -> &'static Path {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT.get_or_init(|| {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("fake-site-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../honeypot-workspace/tests/support/fake_site_cli.rs");
        let exe = dir.join(format!("fake{}", std::env::consts::EXE_SUFFIX));
        let built = Command::new("rustc")
            .args(["--edition=2021", "-o"])
            .arg(&exe)
            .arg(source)
            .output()
            .expect("rustc runs");
        let said = String::from_utf8_lossy(&built.stderr);
        assert!(built.status.success(), "{said}");
        exe
    })
}

/// `gh` or `az`, in a folder of its own.
pub struct Tool {
    dir: TempDir,
    pub program: PathBuf,
}

impl Tool {
    /// `created`: what `create` prints. `open`: what `list` gives from then on.
    fn new(program: impl FnOnce(&Path) -> PathBuf, created: &str, open: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("created.txt"), created).unwrap();
        std::fs::write(dir.path().join("then-open.json"), open).unwrap();
        let program = program(dir.path());
        Self { dir, program }
    }

    pub fn gh() -> Self {
        Self::new(
            |dir| {
                let exe = dir.join(format!("gh{}", std::env::consts::EXE_SUFFIX));
                std::fs::copy(stand_in(), &exe).unwrap();
                exe
            },
            "Creating pull request\nhttps://github.com/acme/shop/pull/7",
            r#"[{"url":"https://github.com/acme/shop/pull/7","isCrossRepository":false}]"#,
        )
    }

    /// On Windows the real `az` is a script: so is this one.
    pub fn az() -> Self {
        let pr = r#"{"pullRequestId":12,"forkSource":null}"#;
        Self::new(
            |dir| {
                let exe = dir.join(format!("az{}", std::env::consts::EXE_SUFFIX));
                std::fs::copy(stand_in(), &exe).unwrap();
                if !cfg!(windows) {
                    return exe;
                }
                let script = dir.join("az.cmd");
                std::fs::write(&script, "@echo off\r\n\"%~dp0az.exe\" %*\r\n").unwrap();
                script
            },
            pr,
            &format!("[{pr}]"),
        )
    }

    pub fn write(&self, name: &str, text: &str) {
        std::fs::write(self.dir.path().join(name), text).unwrap();
    }

    pub fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.path().join(name)).unwrap_or_default()
    }

    /// The calls holding this word.
    pub fn calls(&self, word: &str) -> Vec<String> {
        let calls = self.read("calls.txt");
        let word = format!("{word:?}");
        calls
            .lines()
            .filter(|call| call.contains(&word))
            .map(str::to_owned)
            .collect()
    }

    /// The host that knows only this tool: the other one is not installed.
    pub fn host(&self) -> CliGitHost {
        let program = self.program.display().to_string();
        CliGitHost::with_programs(program.clone(), program)
    }
}

pub fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(["-c", "user.name=HoneyPot Test"])
        .args(["-c", "user.email=test@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git runs");
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "git {args:?} failed: {said}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// Gives `repo` a remote that reads as `url` and sends its pushes to a new bare repository.
pub fn publish_to(repo: &Path, url: &str, bare: &Path) {
    std::fs::create_dir_all(bare).unwrap();
    git(bare, &["init", "-q", "--bare", "-b", "main"]);
    git(repo, &["remote", "add", "origin", url]);
    let bare = bare.display().to_string();
    git(repo, &["config", "remote.origin.pushurl", &bare]);
}
