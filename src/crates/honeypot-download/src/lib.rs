//! Downloads a file whose size and SHA-256 are known. A cut download goes on where it stopped,
//! now or the next time.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sha2::{Digest as _, Sha256};
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig};

const ATTEMPTS: u32 = 3;
const PROGRESS_EVERY: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DownloadError {
    #[error("{0}")]
    Network(String),
    #[error("{0}")]
    Disk(String),
    /// What the server sent is not the expected file (its name).
    #[error("{0} is not the expected file")]
    Corrupt(String),
}

fn network(e: impl ToString) -> DownloadError {
    DownloadError::Network(e.to_string())
}

fn disk(e: impl ToString) -> DownloadError {
    DownloadError::Disk(e.to_string())
}

/// The file wanted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    /// Its name on the disk.
    pub name: String,
    pub url: String,
    pub size: u64,
    /// In lowercase hexadecimal.
    pub sha256: String,
}

/// A client for the servers of `base` (`https:` only, unless `base` is not).
pub fn agent(base: &str) -> Agent {
    Agent::config_builder()
        .user_agent("honeypot")
        .https_only(base.starts_with("https:"))
        // The certificates of the system: a company may have its own.
        .tls_config(
            TlsConfig::builder()
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .timeout_per_read(Some(Duration::from_secs(60)))
        .build()
        .into()
}

/// Downloads `files` into the folder `to`, and gives their paths. `progress`: the bytes done and
/// the total. A file already there is not asked again.
pub fn download(
    agent: &Agent,
    files: &[Wanted],
    to: &Path,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<Vec<PathBuf>, DownloadError> {
    fs::create_dir_all(to).map_err(disk)?;
    let total = files.iter().map(|f| f.size).sum();
    let mut before = 0;
    let mut told: Option<Instant> = None;
    let mut paths = Vec::new();
    for file in files {
        let mut on = |done: u64| {
            if told.is_none_or(|at| at.elapsed() >= PROGRESS_EVERY) {
                told = Some(Instant::now());
                progress(before + done, total);
            }
        };
        let mut attempt = 1;
        let path = loop {
            match fetch(agent, file, to, &mut on) {
                Ok(path) => break path,
                Err(DownloadError::Network(_)) if attempt < ATTEMPTS => {
                    std::thread::sleep(Duration::from_secs(1) * attempt);
                    attempt += 1;
                }
                Err(e) => return Err(e),
            }
        };
        paths.push(path);
        before += file.size;
    }
    progress(total, total);
    Ok(paths)
}

fn fetch(
    agent: &Agent,
    file: &Wanted,
    to: &Path,
    on: &mut dyn FnMut(u64),
) -> Result<PathBuf, DownloadError> {
    let whole = to.join(&file.name);
    // Only a checked file has its name.
    if fs::metadata(&whole).is_ok_and(|m| m.len() == file.size) {
        return Ok(whole);
    }
    let part = to.join(format!("{}.part", file.name));
    let mut done = fs::metadata(&part).map_or(0, |m| m.len());
    if done > file.size {
        fs::remove_file(&part).map_err(disk)?;
        done = 0;
    }
    if done < file.size {
        receive(agent, file, &part, done, on)?;
    }
    if sha256(&part).map_err(disk)? != file.sha256 {
        fs::remove_file(&part).map_err(disk)?;
        return Err(DownloadError::Corrupt(file.name.clone()));
    }
    fs::rename(&part, &whole).map_err(disk)?;
    Ok(whole)
}

/// Adds what is missing to `part`, which holds the first `done` bytes.
fn receive(
    agent: &Agent,
    file: &Wanted,
    part: &Path,
    mut done: u64,
    on: &mut dyn FnMut(u64),
) -> Result<(), DownloadError> {
    let mut request = agent.get(&file.url);
    if done > 0 {
        request = request.header("Range", format!("bytes={done}-"));
    }
    let mut response = request.call().map_err(network)?;
    match response.status().as_u16() {
        206 if done > 0 => {}
        // The server sends the file from its start.
        200 => done = 0,
        status => {
            // It may refuse to go on from there: the next attempt starts again.
            let _ = fs::remove_file(part);
            return Err(network(format!("HTTP {status}")));
        }
    }
    let mut out = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(done == 0)
        .append(done > 0)
        .open(part)
        .map_err(disk)?;
    // One byte more than expected is enough to know that it is another file.
    let mut body = response.body_mut().as_reader().take(file.size - done + 1);
    let mut buffer = vec![0; 256 * 1024];
    loop {
        let read = body.read(&mut buffer).map_err(network)?;
        if read == 0 {
            break;
        }
        out.write_all(&buffer[..read]).map_err(disk)?;
        done += read as u64;
        on(done.min(file.size));
    }
    if done < file.size {
        return Err(network("the download was cut"));
    }
    Ok(())
}

/// In lowercase hexadecimal.
pub fn sha256(path: &Path) -> std::io::Result<String> {
    let mut hash = Sha256::new();
    std::io::copy(&mut File::open(path)?, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead as _, BufReader};
    use std::net::TcpListener;
    use std::sync::mpsc::{Receiver, channel};

    use super::*;

    fn wanted(base: &str) -> [Wanted; 1] {
        [Wanted {
            name: "tokens.txt".into(),
            url: format!("{base}/tokens.txt"),
            size: 11,
            sha256: "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9".into(),
        }]
    }

    fn fetch_all(
        base: &str,
        to: &Path,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<Vec<PathBuf>, DownloadError> {
        download(&agent(base), &wanted(base), to, progress)
    }

    /// A server that gives `answers` in order: a status, the size it says and what it sends. It
    /// tells the `Range` of each request.
    fn server(
        answers: Vec<(&'static str, usize, &'static str)>,
    ) -> (String, Receiver<Option<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (tell, asked) = channel();
        std::thread::spawn(move || {
            for (status, size, body) in answers {
                let (mut socket, _) = listener.accept().unwrap();
                let range = BufReader::new(socket.try_clone().unwrap())
                    .lines()
                    .map_while(Result::ok)
                    .take_while(|line| !line.is_empty())
                    .filter_map(|line| Some(line.to_lowercase().strip_prefix("range: ")?.into()))
                    .last();
                tell.send(range).unwrap();
                write!(
                    socket,
                    "HTTP/1.1 {status}\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n{body}"
                )
                .unwrap();
            }
        });
        (base, asked)
    }

    #[test]
    fn a_cut_download_goes_on_where_it_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("models").join("test");
        let (base, asked) = server(vec![("200 OK", 11, "hello"), ("206 Partial", 6, " world")]);
        let mut seen = Vec::new();
        fetch_all(&base, &to, &mut |done, total| {
            seen.push((done, total));
        })
        .unwrap();
        assert_eq!(asked.recv().unwrap(), None);
        assert_eq!(asked.recv().unwrap().as_deref(), Some("bytes=5-"));
        assert_eq!(fs::read(to.join("tokens.txt")).unwrap(), b"hello world");
        assert!(!to.join("tokens.txt.part").exists());
        assert_eq!(seen.last(), Some(&(11, 11)));
        // Already there: the server, which has no other answer, is not asked.
        fetch_all(&base, &to, &mut |_, _| {}).unwrap();
    }

    #[test]
    fn a_server_that_starts_again_does_not_double_the_file() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("tokens.txt.part"), "hel").unwrap();
        let (base, _asked) = server(vec![("200 OK", 11, "hello world")]);
        fetch_all(&base, dir.path(), &mut |_, _| {}).unwrap();
        let file = fs::read(dir.path().join("tokens.txt")).unwrap();
        assert_eq!(file, b"hello world");
    }

    #[test]
    fn another_file_is_refused_and_not_kept() {
        for body in ["HELLO WORLD", "hello world and more"] {
            let dir = tempfile::tempdir().unwrap();
            let (base, _asked) = server(vec![("200 OK", body.len(), body)]);
            let failure = fetch_all(&base, dir.path(), &mut |_, _| {}).unwrap_err();
            assert_eq!(failure, DownloadError::Corrupt("tokens.txt".into()));
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        }
    }

    #[test]
    fn a_missing_file_is_a_network_problem() {
        let dir = tempfile::tempdir().unwrap();
        let (base, _asked) = server(vec![("404 Not Found", 0, ""); 3]);
        let failure = fetch_all(&base, dir.path(), &mut |_, _| {}).unwrap_err();
        assert_eq!(failure, network("HTTP 404"));
    }
}
