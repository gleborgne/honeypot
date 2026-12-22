//! Files of the root folder: hashed reads, atomic writes, deletion and names.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::time::Duration;

use sha2::{Digest, Sha256};

use super::WriteError;

/// A file as read: its text and the hash a later write must give back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileText {
    pub text: String,
    pub hash: String,
}

/// Hash of a file's content (SHA-256, lowercase hex).
pub fn content_hash(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Reads a text file; `None` when it does not exist.
pub fn read_text(path: &Path) -> Result<Option<FileText>, WriteError> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(FileText {
            hash: content_hash(&text),
            text,
        })),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(WriteError::io(path)(e)),
    }
}

/// Checks that `path` is still what the client read: `expected` is the hash it read, `None`
/// meaning "the file must not exist". Returns what is on disk.
pub fn check_unchanged(
    path: &Path,
    expected: Option<&str>,
) -> Result<Option<FileText>, WriteError> {
    let current = read_text(path)?;
    let matches = match (&current, expected) {
        (None, None) => true,
        (Some(file), Some(hash)) => file.hash == hash,
        _ => false,
    };
    if matches {
        Ok(current)
    } else {
        Err(WriteError::Conflict {
            path: path.to_path_buf(),
            current: current.map(|f| f.hash),
        })
    }
}

/// Writes `text` to `path` atomically: a temporary file in the same folder, flushed, then
/// renamed over the target (parent folders are created).
pub fn write_atomic(path: &Path, text: &str) -> Result<(), WriteError> {
    let dir = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir).map_err(WriteError::io(dir))?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let tmp = dir.join(format!(".{name}.{}-{nanos}.tmp", std::process::id()));
    let written = (|| {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()
    })();
    if let Err(e) = written {
        let _ = fs::remove_file(&tmp);
        return Err(WriteError::io(&tmp)(e));
    }
    // A sync client or an antivirus may hold the target for a moment: retry the rename.
    let mut attempt = 0;
    loop {
        match fs::rename(&tmp, path) {
            Ok(()) => return Ok(()),
            Err(e) if attempt < 5 && e.kind() == std::io::ErrorKind::PermissionDenied => {
                attempt += 1;
                std::thread::sleep(Duration::from_millis(40 * attempt));
            }
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                return Err(WriteError::io(path)(e));
            }
        }
    }
}

/// Deletes a file after checking it is still what the client read (`expected`, when given).
pub fn remove_file(path: &Path, expected: Option<&str>) -> Result<(), WriteError> {
    let Some(current) = read_text(path)? else {
        return Err(WriteError::NotFound(path.to_path_buf()));
    };
    if let Some(hash) = expected
        && current.hash != hash
    {
        return Err(WriteError::Conflict {
            path: path.to_path_buf(),
            current: Some(current.hash),
        });
    }
    fs::remove_file(path).map_err(WriteError::io(path))
}

/// A name usable as a file or folder name on every platform: `a-z A-Z 0-9 . _ -`, at most 64
/// characters, not starting with `.` or `-`.
pub fn is_valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with(['.', '-'])
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        && !name.ends_with('.')
}

/// A folder name made from a display name: `"My App 2"` → `"my-app-2"`.
pub fn slugify(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        let c = match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c => c,
        };
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out.truncate(64);
    out
}
