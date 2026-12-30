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

mod transcript;
pub use transcript::TranscriptJournal;

use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Seek, SeekFrom, Write};
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::sync::Arc;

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
    /// What it read and wrote, in bytes.
    len: u64,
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

        file.seek(SeekFrom::Start(0)).map_err(io)?;
        let (events, valid_len) = scan_events::<E>(&path, BufReader::new(&file), 1)?;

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
                len: valid_len,
                _marker: PhantomData,
            },
            events,
        ))
    }

    /// Appends a durable event and waits until it is on disk.
    pub fn append(&mut self, event: E) -> Result<EventEnvelope<E>, StoreError> {
        self.append_at(event, Timestamp::now())
    }

    /// [EventLog::append] with the time of the event given by the caller (a journal
    /// whose rules read a clock of their own).
    pub fn append_at(&mut self, event: E, ts: Timestamp) -> Result<EventEnvelope<E>, StoreError> {
        let envelope = EventEnvelope {
            v: E::SCHEMA_VERSION,
            seq: self.next_seq,
            ts,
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
        self.len += line.len() as u64;
        Ok(envelope)
    }

    /// Whether the file holds something else than what went through this journal: it has to be
    /// opened again before anything is written.
    pub fn is_stale(&self) -> bool {
        self.file
            .metadata()
            .is_ok_and(|file| file.len() != self.len)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Sequence number of the next event.
    pub fn next_seq(&self) -> u64 {
        self.next_seq
    }

    /// Events of this journal whose `seq` is `from_seq` or more (see [`read_from`]).
    pub fn read_from(&self, from_seq: u64) -> Result<Vec<EventEnvelope<E>>, StoreError> {
        read_from(&self.path, from_seq)
    }
}

/// Reads the events of a journal whose `seq` is `from_seq` or more, oldest first.
///
/// Read-only API for clients: rewinding an execution, catching up a WebSocket
/// subscriber after a reconnection (`from_seq` = last seq seen + 1). It can run
/// while the service appends to the same file: an incomplete last line is ignored
/// (but never repaired: only [`EventLog::open`] does that). A missing file is an
/// empty journal. Old formats are converted via [`EventPayload::upgrade`].
pub fn read_from<E: EventPayload>(
    path: impl AsRef<Path>,
    from_seq: u64,
) -> Result<Vec<EventEnvelope<E>>, StoreError> {
    let path = path.as_ref();
    let file = match File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => {
            return Err(StoreError::Io {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    let (events, _) = scan_events::<E>(path, BufReader::new(file), from_seq)?;
    Ok(events)
}

/// A snapshot of one append-only journal. Only complete lines advance the cursor.
/// Readers may keep an earlier snapshot while another request catches up.
pub struct JournalTail<E> {
    path: PathBuf,
    created: Option<std::time::SystemTime>,
    offset: u64,
    events: Arc<Vec<EventEnvelope<E>>>,
}

impl<E: EventPayload + Clone> JournalTail<E> {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            created: None,
            offset: 0,
            events: Arc::default(),
        }
    }

    pub fn read(&mut self) -> Result<Arc<Vec<EventEnvelope<E>>>, StoreError> {
        let path = &self.path;
        let io = |source| StoreError::Io {
            path: path.clone(),
            source,
        };
        let mut file = match File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                self.offset = 0;
                self.events = Arc::default();
                return Ok(Arc::clone(&self.events));
            }
            Err(e) => return Err(io(e)),
        };
        let meta = file.metadata().map_err(io)?;
        let created = meta.created().ok();
        if self.created != created || meta.len() < self.offset {
            self.events = Arc::default();
            self.offset = 0;
        }
        self.created = created;
        if meta.len() > self.offset {
            file.seek(SeekFrom::Start(self.offset)).map_err(io)?;
            let (tail, bytes) = match scan_events::<E>(path, BufReader::new(file), 1) {
                Ok(result) => result,
                // On corruption rescan to report the original absolute line number.
                Err(_) if self.offset > 0 => {
                    self.offset = 0;
                    self.events = Arc::default();
                    return self.read();
                }
                Err(error) => return Err(error),
            };
            if !tail.is_empty() {
                Arc::make_mut(&mut self.events).extend(tail);
            }
            self.offset += bytes;
        }
        Ok(Arc::clone(&self.events))
    }
}

/// Reads the complete lines and keeps the events with `seq >= from_seq`.
/// Returns them with the size in bytes of the valid part of the file.
fn scan_events<E: EventPayload>(
    path: &Path,
    reader: impl BufRead,
    from_seq: u64,
) -> Result<(Vec<EventEnvelope<E>>, u64), StoreError> {
    scan_with_offsets(path, reader, from_seq, |_, _| {})
}

fn scan_with_offsets<E: EventPayload>(
    path: &Path,
    mut reader: impl BufRead,
    from_seq: u64,
    mut visit: impl FnMut(&mut EventEnvelope<E>, u64),
) -> Result<(Vec<EventEnvelope<E>>, u64), StoreError> {
    let io = |source| StoreError::Io {
        path: path.to_path_buf(),
        source,
    };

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

        if from_seq > 1 {
            // Cheap pre-parse: skip older events without decoding (or upgrading) them.
            let head: SeqOnly =
                serde_json::from_slice(content).map_err(|source| StoreError::Corrupted {
                    path: path.to_path_buf(),
                    line: line_no,
                    source,
                })?;
            if head.seq < from_seq {
                valid_len += read as u64;
                continue;
            }
        }

        let mut parsed = parse_line::<E>(content).map_err(|err| match err {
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
        visit(&mut parsed, valid_len);
        events.push(parsed);
        valid_len += read as u64;
    }

    Ok((events, valid_len))
}

#[derive(serde::Deserialize)]
struct SeqOnly {
    seq: u64,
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
        // Projections can distinguish facts that were not recorded by older writers.
        v: raw.v,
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

    /// Test-only payload at version 1. Version 0 named the field `old_name`.
    #[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    #[serde(tag = "type", rename_all = "snake_case")]
    enum Renamed {
        Hello { name: String },
    }

    impl EventPayload for Renamed {
        const SCHEMA_VERSION: u32 = 1;

        fn upgrade(
            from: u32,
            mut raw: serde_json::Value,
        ) -> Result<serde_json::Value, UpgradeError> {
            match from {
                0 => {
                    if let Some(obj) = raw.as_object_mut()
                        && let Some(value) = obj.remove("old_name")
                    {
                        obj.insert("name".into(), value);
                    }
                    Ok(raw)
                }
                _ => Err(UpgradeError::Unsupported {
                    found: from,
                    current: Self::SCHEMA_VERSION,
                }),
            }
        }
    }

    #[test]
    fn old_versions_are_upgraded_on_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.jsonl");
        fs::write(
            &path,
            concat!(
                "{\"v\":0,\"seq\":1,\"ts\":\"2026-12-01T00:00:00Z\",",
                "\"event\":{\"type\":\"hello\",\"old_name\":\"a\"}}\n",
            ),
        )
        .unwrap();

        let (mut log, events) = EventLog::<Renamed>::open(&path).unwrap();
        assert_eq!(events[0].v, 0);
        assert_eq!(events[0].event, Renamed::Hello { name: "a".into() });

        // Mixed old and new lines in the same file.
        log.append(Renamed::Hello { name: "b".into() }).unwrap();
        let all = read_from::<Renamed>(&path, 1).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[1].event, Renamed::Hello { name: "b".into() });
    }

    #[test]
    fn read_from_returns_the_tail_and_tolerates_a_partial_line() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.jsonl");
        assert!(read_from::<GlobalEvent>(&path, 1).unwrap().is_empty());

        let (mut log, _) = EventLog::<GlobalEvent>::open(&path).unwrap();
        for n in 1..=5 {
            log.append(sample(n)).unwrap();
        }
        // A write in progress by the service.
        let mut f = OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(br#"{"v":1,"seq":6,"#).unwrap();
        drop(f);

        let tail = log.read_from(4).unwrap();
        assert_eq!(tail.iter().map(|e| e.seq).collect::<Vec<_>>(), [4, 5]);
        assert_eq!(read_from::<GlobalEvent>(&path, 1).unwrap().len(), 5);
        assert!(read_from::<GlobalEvent>(&path, 99).unwrap().is_empty());
        // The reader never repairs the file.
        assert!(fs::read_to_string(&path).unwrap().ends_with(r#""seq":6,"#));
    }

    #[test]
    fn tail_reuses_complete_lines_and_recovers_after_truncation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.jsonl");
        let mut tail = JournalTail::<GlobalEvent>::new(path.clone());
        assert!(tail.read().unwrap().is_empty());
        let (mut log, _) = EventLog::<GlobalEvent>::open(&path).unwrap();
        log.append(sample(1)).unwrap();
        let first = tail.read().unwrap();
        let offset = tail.offset;
        log.append(sample(2)).unwrap();
        drop(log);
        let full = fs::read(&path).unwrap();
        fs::write(&path, &full[..full.len() - 1]).unwrap();
        assert!(Arc::ptr_eq(&first, &tail.read().unwrap()));
        assert_eq!(tail.offset, offset);
        OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(b"\n")
            .unwrap();
        let second = tail.read().unwrap();
        assert_eq!(second.len(), 2);
        assert_eq!(first.len(), 1);
        assert!(Arc::ptr_eq(&second, &tail.read().unwrap()));
        fs::write(&path, &full[..offset as usize]).unwrap();
        assert_eq!(tail.read().unwrap(), first);
        OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(b"bad\n")
            .unwrap();
        assert!(matches!(
            tail.read(),
            Err(StoreError::Corrupted { line: 2, .. })
        ));
    }

    #[test]
    #[ignore = "manual timing, run with --ignored --nocapture"]
    fn measure_journal_tail() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.jsonl");
        let mut file = std::io::BufWriter::new(File::create(&path).unwrap());
        let mut tail = JournalTail::<GlobalEvent>::new(path.clone());
        let mut full_times = Vec::new();
        let mut tail_times = Vec::new();
        for seq in 1..=10_031 {
            let envelope = EventEnvelope {
                v: GlobalEvent::SCHEMA_VERSION,
                seq,
                ts: Timestamp::now(),
                event: sample(seq as u32),
            };
            serde_json::to_writer(&mut file, &envelope).unwrap();
            writeln!(file).unwrap();
            if seq < 10_000 {
                continue;
            }
            file.flush().unwrap();
            if seq == 10_000 {
                tail.read().unwrap();
                continue;
            }
            let start = std::time::Instant::now();
            let full = read_from::<GlobalEvent>(&path, 1).unwrap();
            full_times.push(start.elapsed());
            let start = std::time::Instant::now();
            let snapshot = tail.read().unwrap();
            tail_times.push(start.elapsed());
            assert_eq!(snapshot.as_ref(), &full);
        }
        full_times.sort();
        tail_times.sort();
        eprintln!(
            "31 appends after 10000 events, median full {:?}, tail {:?}",
            full_times[15], tail_times[15]
        );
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
