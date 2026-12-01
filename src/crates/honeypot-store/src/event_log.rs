//! Append-only JSONL journal.
//!
//! Rules (spec §3):
//! - one line = one JSON event, terminated by `\n`;
//! - each append is forced to disk (`fsync`): these are the **durable** events;
//! - on load, a last line cut short by a crash is ignored **and removed**
//!   from the file, so that the next append starts on a clean line;
//! - an unreadable line in the middle of the file is real corruption: error.
//!
//! Streaming deltas do not go through here: they are broadcast in memory.

use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Seek, SeekFrom, Write};
use std::marker::PhantomData;
use std::path::{Path, PathBuf};

use honeypot_core::event::{EventEnvelope, EventPayload, UpgradeError};
use jiff::Timestamp;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("I/O on {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{path}, line {line}: invalid JSON: {source}")]
    Corrupted {
        path: PathBuf,
        line: usize,
        #[source]
        source: serde_json::Error,
    },
    #[error("{path}, line {line}: {source}")]
    Upgrade {
        path: PathBuf,
        line: usize,
        #[source]
        source: UpgradeError,
    },
    #[error("cannot serialize: {0}")]
    Serialize(#[from] serde_json::Error),
}

/// Journal of events of type `E`, opened for exclusive writing by the service.
pub struct EventLog<E> {
    path: PathBuf,
    file: File,
    next_seq: u64,
    _marker: PhantomData<fn() -> E>,
}

impl<E: EventPayload> EventLog<E> {
    /// Opens (or creates) the journal and also returns the events already present.
    ///
    /// Old formats are converted on the fly via [`EventPayload::upgrade`].
    pub fn open(path: impl AsRef<Path>) -> Result<(Self, Vec<EventEnvelope<E>>), StoreError> {
        let path = path.as_ref().to_path_buf();
        let io = |source| StoreError::Io {
            path: path.clone(),
            source,
        };

        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(io)?;
        }
        let mut file = OpenOptions::new()
            .read(true)
            .append(true)
            .create(true)
            .open(&path)
            .map_err(io)?;

        let (events, valid_len) = read_events::<E>(&path, &mut file)?;

        let file_len = file.metadata().map_err(io)?.len();
        if valid_len < file_len {
            tracing::warn!(
                path = %path.display(),
                dropped_bytes = file_len - valid_len,
                "incomplete last line ignored (crash during a write?)"
            );
            // On Windows, a file opened in `append` mode cannot be truncated:
            // we go through a second plain write handle.
            let truncator = OpenOptions::new().write(true).open(&path).map_err(io)?;
            truncator.set_len(valid_len).map_err(io)?;
            truncator.sync_all().map_err(io)?;
        }

        let next_seq = events.last().map_or(1, |e| e.seq + 1);
        Ok((
            Self {
                path,
                file,
                next_seq,
                _marker: PhantomData,
            },
            events,
        ))
    }

    /// Appends a durable event and waits until it is on disk.
    pub fn append(&mut self, event: E) -> Result<EventEnvelope<E>, StoreError> {
        let envelope = EventEnvelope {
            v: E::SCHEMA_VERSION,
            seq: self.next_seq,
            ts: Timestamp::now(),
            event,
        };
        let mut line = serde_json::to_vec(&envelope)?;
        line.push(b'\n');

        // A single `write_all`: the line arrives whole, or cut off at end of file
        // (a case handled on the next open).
        self.file
            .write_all(&line)
            .map_err(|source| StoreError::Io {
                path: self.path.clone(),
                source,
            })?;
        self.file.sync_data().map_err(|source| StoreError::Io {
            path: self.path.clone(),
            source,
        })?;

        self.next_seq += 1;
        Ok(envelope)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Sequence number of the next event.
    pub fn next_seq(&self) -> u64 {
        self.next_seq
    }
}

/// Reads the complete lines. Returns the events and the size in bytes of the valid part.
fn read_events<E: EventPayload>(
    path: &Path,
    file: &mut File,
) -> Result<(Vec<EventEnvelope<E>>, u64), StoreError> {
    let io = |source| StoreError::Io {
        path: path.to_path_buf(),
        source,
    };
    file.seek(SeekFrom::Start(0)).map_err(io)?;

    let mut reader = BufReader::new(&*file);
    let mut events = Vec::new();
    let mut valid_len = 0u64;
    let mut line_no = 0usize;
    let mut buf = Vec::new();

    loop {
        buf.clear();
        let read = reader.read_until(b'\n', &mut buf).map_err(io)?;
        if read == 0 {
            break;
        }
        line_no += 1;

        // No trailing `\n`: interrupted write. Stop here.
        if buf.last() != Some(&b'\n') {
            break;
        }
        let content = trim_line(&buf);
        if content.is_empty() {
            valid_len += read as u64;
            continue;
        }

        let parsed = parse_line::<E>(content).map_err(|err| match err {
            LineError::Json(source) => StoreError::Corrupted {
                path: path.to_path_buf(),
                line: line_no,
                source,
            },
            LineError::Upgrade(source) => StoreError::Upgrade {
                path: path.to_path_buf(),
                line: line_no,
                source,
            },
        })?;
        events.push(parsed);
        valid_len += read as u64;
    }

    Ok((events, valid_len))
}

fn trim_line(buf: &[u8]) -> &[u8] {
    let mut end = buf.len();
    while end > 0 && matches!(buf[end - 1], b'\n' | b'\r') {
        end -= 1;
    }
    &buf[..end]
}

enum LineError {
    Json(serde_json::Error),
    Upgrade(UpgradeError),
}

fn parse_line<E: EventPayload>(content: &[u8]) -> Result<EventEnvelope<E>, LineError> {
    let raw: EventEnvelope<serde_json::Value> =
        serde_json::from_slice(content).map_err(LineError::Json)?;
    let event = if raw.v == E::SCHEMA_VERSION {
        raw.event
    } else {
        E::upgrade(raw.v, raw.event).map_err(LineError::Upgrade)?
    };
    Ok(EventEnvelope {
        v: E::SCHEMA_VERSION,
        seq: raw.seq,
        ts: raw.ts,
        event: serde_json::from_value(event).map_err(LineError::Json)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_core::{GlobalEvent, ProjectId};

    fn sample(n: u32) -> GlobalEvent {
        GlobalEvent::ProjectRemoved {
            project: ProjectId::from(format!("p{n}")),
        }
    }

    #[test]
    fn append_then_reopen_replays_events() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("global/events.jsonl");

        let (mut log, existing) = EventLog::<GlobalEvent>::open(&path).unwrap();
        assert!(existing.is_empty());
        log.append(sample(1)).unwrap();
        log.append(sample(2)).unwrap();
        drop(log);

        let (log, events) = EventLog::<GlobalEvent>::open(&path).unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[1].seq, 2);
        assert_eq!(events[1].event, sample(2));
        assert_eq!(log.next_seq(), 3);
    }

    #[test]
    fn truncated_last_line_is_dropped_and_repaired() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.jsonl");

        let (mut log, _) = EventLog::<GlobalEvent>::open(&path).unwrap();
        log.append(sample(1)).unwrap();
        drop(log);

        // Simulates a crash in the middle of a write.
        let mut f = OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(br#"{"v":1,"seq":2,"ts":"2026-"#).unwrap();
        drop(f);

        let (mut log, events) = EventLog::<GlobalEvent>::open(&path).unwrap();
        assert_eq!(events.len(), 1);
        log.append(sample(3)).unwrap();
        drop(log);

        let (_, events) = EventLog::<GlobalEvent>::open(&path).unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[1].seq, 2);
        assert_eq!(events[1].event, sample(3));
    }

    #[test]
    fn corrupted_middle_line_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.jsonl");
        fs::write(&path, "not json\n{}\n").unwrap();

        let err = EventLog::<GlobalEvent>::open(&path).err().unwrap();
        assert!(matches!(err, StoreError::Corrupted { line: 1, .. }));
    }

    #[test]
    fn unknown_schema_version_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.jsonl");
        fs::write(
            &path,
            "{\"v\":99,\"seq\":1,\"ts\":\"2026-12-01T00:00:00Z\",\"event\":{}}\n",
        )
        .unwrap();

        let err = EventLog::<GlobalEvent>::open(&path).err().unwrap();
        assert!(matches!(err, StoreError::Upgrade { .. }));
    }
}
