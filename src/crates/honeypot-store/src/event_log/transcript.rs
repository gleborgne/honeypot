//! Read model for the session route. Only this model ever sees offsets in
//! place of tool payloads. Materialize them before returning a page.
use super::{StoreError, scan_with_offsets};
use honeypot_core::projection::{TranscriptEntry, TranscriptIndex, TranscriptItem};
use honeypot_core::{EventEnvelope, ExecutionEvent};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

type Events = Vec<EventEnvelope<ExecutionEvent>>;

#[derive(Default, Serialize, Deserialize)]
struct Agent {
    #[serde(skip)]
    revision: Arc<()>,
    index: TranscriptIndex,
    entries: Vec<TranscriptEntry>,
}

#[derive(Default, Serialize, Deserialize)]
struct State {
    created: Option<SystemTime>,
    offset: u64,
    boundary: [u8; 8],
    agents: BTreeMap<String, Agent>,
    events: Arc<Events>,
}

/// Disposable, versioned checkpoint. Limit disk overhead to one small file
/// per large run and never put snapshots among the numbered engine snapshots.
const INTERVAL: u64 = 2 * 1024 * 1024;
const MAX_CHECKPOINT: u64 = 8 * 1024 * 1024;

#[derive(Default)]
pub struct TranscriptJournal {
    state: State,
    saved_at: u64,
    bytes: usize,
    modified: Option<SystemTime>,
}

impl TranscriptJournal {
    fn checkpoint(path: &Path) -> PathBuf {
        path.with_file_name("transcripts-v1.cache")
    }

    fn restore(path: &Path, created: Option<SystemTime>, len: u64) -> Option<State> {
        let cache = Self::checkpoint(path);
        if created.is_none() || len < INTERVAL || fs::metadata(&cache).ok()?.len() > MAX_CHECKPOINT
        {
            return None;
        }
        let bytes = fs::read(cache).ok()?;
        let (sum, data) = bytes.split_at_checked(8)?;
        if sum != checksum(data) {
            return None;
        }
        let state: State = serde_json::from_slice(data).ok()?;
        (state.created == created
            && state.offset <= len
            && boundary(path, state.offset)? == state.boundary)
            .then_some(state)
    }

    pub fn checkpoint_due(&self) -> bool {
        self.state.offset.saturating_sub(self.saved_at) >= INTERVAL
    }

    pub fn save(&mut self, path: &Path) {
        if !self.checkpoint_due() {
            return;
        }
        self.saved_at = self.state.offset;
        if self.bytes > MAX_CHECKPOINT as usize * 4 {
            return;
        }
        let Some(sample) = boundary(path, self.saved_at) else {
            return;
        };
        self.state.boundary = sample;
        let mut bytes = vec![0; 8];
        if serde_json::to_writer(&mut bytes, &self.state).is_err()
            || bytes.len() as u64 > MAX_CHECKPOINT
            || bytes.len() as u64 > self.saved_at / 2
        {
            return;
        }
        let sum = checksum(&bytes[8..]);
        bytes[..8].copy_from_slice(&sum);
        let target = Self::checkpoint(path);
        let temp = target.with_extension("tmp");
        if fs::write(&temp, bytes).is_ok() {
            let _ = fs::rename(temp, target);
        }
    }

    /// Approximate retained bytes including both metadata and entries.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Compact events for session settings and at_rest only. The tool JSON
    /// fields contain byte offsets, never use these events as API responses.
    pub fn metadata(&self) -> &Arc<Events> {
        &self.state.events
    }

    /// Update all previously opened agents. A read races only with appends:
    /// scan_with_offsets stops at the last complete line.
    pub fn refresh(&mut self, path: &Path) -> Result<bool, StoreError> {
        let io = |source| StoreError::Io {
            path: path.into(),
            source,
        };
        let mut file = match File::open(path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                *self = Self::default();
                return Ok(true);
            }
            Err(e) => return Err(io(e)),
        };
        let meta = file.metadata().map_err(io)?;
        let created = meta.created().ok();
        let modified = meta.modified().ok();
        let reset = self.state.created != created
            || meta.len() < self.state.offset
            || (meta.len() == self.state.offset && modified != self.modified);
        if reset {
            *self = Self::default();
        }
        self.modified = modified;
        if self.state.offset == 0 {
            self.state = Self::restore(path, created, meta.len()).unwrap_or_default();
            self.state.created = created;
            self.saved_at = self.state.offset;
            self.bytes = weight(&self.state.events);
        }
        let offset = self.state.offset;
        if offset == meta.len() {
            return Ok(reset);
        }
        file.seek(SeekFrom::Start(offset)).map_err(io)?;
        let (tail, bytes) = scan_with_offsets(path, BufReader::new(file), 1, |env, at| {
            match &mut env.event {
                ExecutionEvent::ToolCall { input, .. } => *input = (offset + at).into(),
                ExecutionEvent::ToolResult { output, .. } => *output = (offset + at).into(),
                _ => {}
            }
        })?;
        self.state.offset += bytes;
        if tail.is_empty() {
            return Ok(reset);
        }
        for (agent, view) in &mut self.state.agents {
            if view.index.extend(&mut view.entries, &tail, agent) {
                view.revision = Arc::default();
            }
        }
        self.bytes += weight(&tail);
        Arc::make_mut(&mut self.state.events).extend(tail);
        Ok(true)
    }

    /// Identity of the projected entries, independent of other sessions.
    pub fn revision(&self, agent: &str) -> Option<Arc<()>> {
        self.state
            .agents
            .get(agent)
            .map(|view| view.revision.clone())
    }

    pub fn page(
        &mut self,
        path: &Path,
        agent: &str,
        start: impl FnOnce(&[TranscriptEntry]) -> usize,
    ) -> Result<(Vec<TranscriptEntry>, bool, usize), StoreError> {
        let view = self
            .state
            .agents
            .entry(agent.to_owned())
            .or_insert_with(|| {
                let mut view = Agent::default();
                view.index
                    .extend(&mut view.entries, &self.state.events, agent);
                view
            });
        let at = start(&view.entries);
        let mut entries = view.entries[at..].to_vec();
        // Account for compact entries before hydration, then charge the
        // actual bytes read. Never serialize large tool payloads to weigh them.
        let mut bytes = entries.capacity() * size_of::<TranscriptEntry>()
            + serde_json::to_vec(&entries)?.len() * 2;
        let mut file = None;
        let io = |source| StoreError::Io {
            path: path.into(),
            source,
        };
        let mut fetch = |value: &serde_json::Value| -> Result<ExecutionEvent, StoreError> {
            let offset = value
                .as_u64()
                .ok_or_else(|| io(std::io::ErrorKind::InvalidData.into()))?;
            if file.is_none() {
                file = Some(BufReader::new(File::open(path).map_err(io)?));
            }
            let reader = file.as_mut().expect("opened the journal above");
            reader.seek(SeekFrom::Start(offset)).map_err(io)?;
            let mut line = Vec::new();
            bytes += reader.read_until(b'\n', &mut line).map_err(io)? * 2;
            let (mut events, _) =
                scan_with_offsets::<ExecutionEvent>(path, &line[..], 1, |_, _| {})?;
            Ok(events
                .pop()
                .ok_or_else(|| io(std::io::ErrorKind::UnexpectedEof.into()))?
                .event)
        };
        for entry in &mut entries {
            if let TranscriptItem::ToolCall { input, output, .. } = &mut entry.item {
                let ExecutionEvent::ToolCall {
                    input: original, ..
                } = fetch(input)?
                else {
                    return Err(io(std::io::ErrorKind::InvalidData.into()));
                };
                *input = original;
                if let Some(value) = output {
                    let ExecutionEvent::ToolResult {
                        output: original, ..
                    } = fetch(value)?
                    else {
                        return Err(io(std::io::ErrorKind::InvalidData.into()));
                    };
                    *value = original;
                }
            }
        }
        Ok((entries, at > 0, bytes))
    }
}

// A replacement can inherit the old creation time on Windows. Validate
// both ends of the checkpoint prefix without rereading the whole journal.
fn boundary(path: &Path, offset: u64) -> Option<[u8; 8]> {
    let mut file = File::open(path).ok()?;
    let mut sample = [0; 512];
    file.read_exact(&mut sample[..256]).ok()?;
    file.seek(SeekFrom::Start(offset.checked_sub(256)?)).ok()?;
    file.read_exact(&mut sample[256..]).ok()?;
    Some(checksum(&sample))
}

fn weight(events: &[EventEnvelope<ExecutionEvent>]) -> usize {
    // Charge for both the event and its projected copy, plus lookup tables.
    events.len() * (size_of::<EventEnvelope<ExecutionEvent>>() + size_of::<TranscriptEntry>() + 256)
        + serde_json::to_vec(events).map_or(0, |v| v.len() * 2)
}

fn checksum(bytes: &[u8]) -> [u8; 8] {
    use std::hash::{DefaultHasher, Hasher};
    let mut hash = DefaultHasher::new();
    hash.write(bytes);
    hash.finish().to_le_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EventLog, read_from};
    use honeypot_core::projection::transcript;
    use std::io::Write;

    fn call(id: &str) -> ExecutionEvent {
        ExecutionEvent::ToolCall {
            step: "build".into(),
            agent: "dev".into(),
            call_id: Some(id.into()),
            tool: "read".into(),
            input: serde_json::json!({"file":"x"}),
        }
    }

    fn result(id: &str, output: serde_json::Value) -> ExecutionEvent {
        ExecutionEvent::ToolResult {
            step: "build".into(),
            agent: "dev".into(),
            call_id: id.into(),
            output,
            is_error: false,
            attachments: vec![],
        }
    }

    #[test]
    fn large_run_restores_open_matches_and_reads_only_the_requested_details() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.jsonl");
        let (mut log, _) = EventLog::open(&path).unwrap();
        log.append(call("old")).unwrap();
        log.append(result("old", "x".repeat(9 * 1024 * 1024).into()))
            .unwrap();
        log.append(call("pending")).unwrap();
        let mut journal = TranscriptJournal::default();
        journal.refresh(&path).unwrap();
        let (entries, older, _) = journal.page(&path, "dev", |_| 1).unwrap();
        assert!(older);
        assert_eq!(entries.len(), 1);
        assert!(journal.bytes() < 65536);
        journal.save(&path);
        let checkpoint = TranscriptJournal::checkpoint(&path);
        assert!(fs::metadata(&checkpoint).unwrap().len() < 65536);
        let offset = journal.state.offset;
        log.append(result("pending", serde_json::Value::Null))
            .unwrap();
        let mut cold = TranscriptJournal::default();
        cold.refresh(&path).unwrap();
        if path.metadata().unwrap().created().is_ok() {
            assert_eq!(cold.saved_at, offset);
            assert!(cold.revision("dev").is_some());
        }
        let expected = transcript(&read_from(&path, 1).unwrap(), "dev");
        assert_eq!(cold.page(&path, "dev", |_| 1).unwrap().0, expected[1..]);
        assert_eq!(cold.page(&path, "dev", |_| 0).unwrap().0, expected);
        fs::write(&checkpoint, b"corrupt checkpoint").unwrap();
        let mut fallback = TranscriptJournal::default();
        fallback.refresh(&path).unwrap();
        assert_eq!(fallback.page(&path, "dev", |_| 1).unwrap().0, expected[1..]);
        drop(log);
        fs::write(&path, b"").unwrap();
        fallback.refresh(&path).unwrap();
        assert!(fallback.metadata().is_empty());
    }

    #[test]
    fn concurrent_appends_never_mix_revisions_and_ignore_an_incomplete_line() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.jsonl");
        let (mut log, _) = EventLog::open(&path).unwrap();
        let mut journal = TranscriptJournal::default();
        let writer = std::thread::spawn(move || {
            for i in 0..10 {
                log.append(call(&i.to_string())).unwrap();
                log.append(result(&i.to_string(), i.into())).unwrap();
            }
        });
        loop {
            let finished = writer.is_finished();
            journal.refresh(&path).unwrap();
            let prefix = journal.metadata().len();
            let all = read_from(&path, 1).unwrap();
            assert_eq!(
                journal.page(&path, "dev", |_| 0).unwrap().0,
                transcript(&all[..prefix], "dev")
            );
            if finished {
                break;
            }
        }
        writer.join().unwrap();
        let revision = journal.revision("dev").unwrap();
        let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(b"{").unwrap();
        assert!(!journal.refresh(&path).unwrap());
        assert_eq!(journal.metadata().len(), 20);
        assert!(Arc::ptr_eq(&revision, &journal.revision("dev").unwrap()));
    }
}
