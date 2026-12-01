//! A child spawns a grandchild; killing or dropping the supervised child kills both.

use std::path::Path;
use std::time::{Duration, Instant};

use honeypot_process::{SpawnSpec, SupervisedChild};

/// Starts a shell that launches a long-lived grandchild and writes its pid to `pidfile`.
fn spec_with_grandchild(pidfile: &Path) -> SpawnSpec {
    #[cfg(windows)]
    {
        let script = format!(
            "$p = Start-Process -PassThru -WindowStyle Hidden ping -ArgumentList '-n','120','127.0.0.1'; \
             Set-Content -NoNewline -Path '{}' -Value $p.Id; Start-Sleep 120",
            pidfile.display()
        );
        SpawnSpec::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", &script])
    }
    #[cfg(unix)]
    {
        let script = format!("sleep 120 & echo $! > '{}'; wait", pidfile.display());
        SpawnSpec::new("sh").args(["-c", &script])
    }
}

async fn read_pid(pidfile: &Path) -> u32 {
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        if let Ok(text) = std::fs::read_to_string(pidfile)
            && let Ok(pid) = text.trim().parse::<u32>()
        {
            return pid;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("grandchild pid never written");
}

fn is_alive(pid: u32) -> bool {
    #[cfg(windows)]
    {
        let out = std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .output()
            .expect("tasklist");
        String::from_utf8_lossy(&out.stdout).contains(&pid.to_string())
    }
    #[cfg(unix)]
    {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }
}

async fn wait_dead(pid: u32) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if !is_alive(pid) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("grandchild {pid} survived");
}

#[tokio::test]
async fn kill_tree_kills_child_and_grandchild() {
    let dir = tempfile::tempdir().expect("tempdir");
    let pidfile = dir.path().join("pid");
    let mut child = SupervisedChild::spawn(&spec_with_grandchild(&pidfile)).expect("spawn");
    let grandchild = read_pid(&pidfile).await;
    assert!(is_alive(grandchild));

    child.kill_tree();
    let status = child.wait().await.expect("wait");
    assert!(!status.success());
    wait_dead(grandchild).await;
}

#[tokio::test]
async fn drop_kills_child_and_grandchild() {
    let dir = tempfile::tempdir().expect("tempdir");
    let pidfile = dir.path().join("pid");
    let child = SupervisedChild::spawn(&spec_with_grandchild(&pidfile)).expect("spawn");
    let grandchild = read_pid(&pidfile).await;
    assert!(is_alive(grandchild));

    drop(child);
    wait_dead(grandchild).await;
}

#[tokio::test]
async fn spawn_reports_missing_program() {
    let err = SupervisedChild::spawn(&SpawnSpec::new("honeypot-no-such-program")).unwrap_err();
    assert!(err.to_string().contains("honeypot-no-such-program"));
}
