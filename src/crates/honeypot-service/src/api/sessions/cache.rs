//! Serialise catch-up per execution. Never hold the LRU lock across I/O.
use super::{ApiError, ApiResult, Core, Events, ExecutionId, Recorded, SavedTranscript, window};
use crate::core::lock;
use honeypot_core::projection::{sessions, transcript};
use honeypot_store::TranscriptJournal;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

const BUDGET: usize = 32 * 1024 * 1024;
const IDLE: Duration = Duration::from_secs(120);

#[derive(Clone, Default)]
pub(crate) struct TranscriptCache(Arc<Mutex<VecDeque<Slot>>>);

struct Slot {
    id: ExecutionId,
    used: Instant,
    bytes: usize,
    run: Arc<Mutex<Run>>,
}

#[derive(Default)]
struct Run {
    path: Option<PathBuf>,
    journal: TranscriptJournal,
    pages: VecDeque<Page>,
}

struct Page {
    agent: String,
    limit: Option<usize>,
    source: Weak<Events>,
    revision: Option<Arc<()>>,
    saved: Arc<SavedTranscript>,
    older: bool,
    bytes: usize,
}

type Answer = (Arc<Events>, Arc<SavedTranscript>, bool);

impl TranscriptCache {
    pub(crate) fn prune(&self) {
        lock(&self.0).retain(|s| s.used.elapsed() < IDLE);
    }

    pub(crate) fn forget(&self, id: &ExecutionId) {
        lock(&self.0).retain(|s| s.id != *id);
    }

    fn slot(&self, id: &ExecutionId) -> Arc<Mutex<Run>> {
        let mut slots = lock(&self.0);
        let mut slot = slots
            .iter()
            .position(|s| s.id == *id)
            .and_then(|i| slots.remove(i))
            .unwrap_or_else(|| Slot {
                id: id.clone(),
                used: Instant::now(),
                bytes: 0,
                run: Arc::default(),
            });
        slot.used = Instant::now();
        let run = slot.run.clone();
        slots.push_front(slot);
        slots.truncate(8);
        run
    }

    fn account(&self, run: &Arc<Mutex<Run>>, bytes: usize) {
        let mut slots = lock(&self.0);
        if let Some(slot) = slots.iter_mut().find(|s| Arc::ptr_eq(&s.run, run)) {
            slot.bytes = bytes;
        }
        let mut left = BUDGET;
        slots.retain(|s| {
            if s.bytes > left {
                return false;
            }
            left -= s.bytes;
            true
        });
    }

    /// Coalesce bursts. If a reader is catching up, its next read can
    /// always recover missed notifications from the journal.
    pub(crate) fn after_append(&self, id: &ExecutionId) {
        let Some(run) = lock(&self.0)
            .iter()
            .find(|s| s.id == *id)
            .map(|s| s.run.clone())
        else {
            return;
        };
        let Ok(current) = run.try_lock() else { return };
        let Some(path) = current.path.clone() else {
            return;
        };
        drop(current);
        let cache = self.clone();
        tokio::task::spawn_blocking(move || {
            let Ok(mut state) = run.try_lock() else {
                return;
            };
            if state.path.as_ref() == Some(&path) && state.journal.refresh(&path).is_ok() {
                state.journal.save(&path);
                cache.account(&run, state.bytes());
            }
        });
    }

    /// The events of a run for what never looks into the calls of the tools: their content is
    /// left out. Only what was added since the last read is decoded, however long the journal is.
    pub(in crate::api) fn outline(&self, id: &ExecutionId, path: &Path) -> ApiResult<Arc<Events>> {
        let slot = self.slot(id);
        let mut run = lock(&slot);
        run.follow(path)?;
        let events = run.journal.metadata().clone();
        self.account(&slot, run.bytes());
        Ok(events)
    }

    pub(super) fn open(
        &self,
        core: &Core,
        id: &ExecutionId,
        agent: &str,
        limit: Option<usize>,
    ) -> ApiResult<Answer> {
        let exec = core.exec_ref(id).ok_or_else(|| {
            ApiError::not_found("unknown_execution", format!("no execution {id}"))
        })?;
        let path = exec.folder.run_events(id);
        // Share the ordinary journal reader with sessions and thread for tiny
        // full responses. No tool indirection or extra file reads needed.
        if limit.is_none() && path.metadata().is_ok_and(|m| m.len() <= 65536) {
            let events = core.run_events(&path)?;
            let saved = self.read(id, agent, &events)?;
            return Ok((events, saved, false));
        }
        self.load(id, agent, Some(&path), None, limit)
    }

    pub(super) fn read(
        &self,
        id: &ExecutionId,
        agent: &str,
        events: &Arc<Events>,
    ) -> ApiResult<Arc<SavedTranscript>> {
        self.load(id, agent, None, Some(events), None)
            .map(|(_, saved, _)| saved)
    }

    fn load(
        &self,
        id: &ExecutionId,
        agent: &str,
        path: Option<&Path>,
        events: Option<&Arc<Events>>,
        limit: Option<usize>,
    ) -> ApiResult<Answer> {
        let slot = self.slot(id);
        let mut run = lock(&slot);
        let result = run.page(id, agent, path, events, limit);
        self.account(&slot, run.bytes());
        // A first visit to an old journal can create a checkpoint even
        // when there are no further writes. Keep it off the response path.
        if run.journal.checkpoint_due()
            && let Some(path) = path
        {
            let path = path.to_owned();
            let pending = Arc::downgrade(&slot);
            if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                runtime.spawn_blocking(move || {
                    if let Some(slot) = pending.upgrade() {
                        let mut run = lock(&slot);
                        if run.path.as_ref() == Some(&path) {
                            run.journal.save(&path);
                        }
                    }
                });
            }
        }
        result
    }
}

impl Run {
    fn bytes(&self) -> usize {
        self.journal.bytes() + self.pages.iter().map(|p| p.bytes).sum::<usize>()
    }

    fn follow(&mut self, path: &Path) -> ApiResult<()> {
        if self.path.as_deref() != Some(path) {
            *self = Self {
                path: Some(path.into()),
                ..Self::default()
            };
        }
        self.journal.refresh(path)?;
        Ok(())
    }

    fn page(
        &mut self,
        id: &ExecutionId,
        agent: &str,
        path: Option<&Path>,
        events: Option<&Arc<Events>>,
        limit: Option<usize>,
    ) -> ApiResult<Answer> {
        let events = if let Some(path) = path {
            self.follow(path)?;
            self.journal.metadata().clone()
        } else {
            events
                .expect("a supplied snapshot when there is no path")
                .clone()
        };
        let source = Arc::downgrade(&events);
        let revision = path.and_then(|_| self.journal.revision(agent));
        if let Some(i) = self.pages.iter().position(|p| {
            p.agent == agent
                && p.limit == limit
                && (p.source.ptr_eq(&source)
                    || p.revision
                        .as_ref()
                        .zip(revision.as_ref())
                        .is_some_and(|(x, y)| Arc::ptr_eq(x, y)))
        }) {
            let mut page = self.pages.remove(i).expect("position found above");
            if !page.source.ptr_eq(&source) {
                // A different agent may still have changed a shared account.
                Arc::make_mut(&mut page.saved).recorded = Recorded::of(&events, agent);
                page.source = source;
            }
            let answer = (events, page.saved.clone(), page.older);
            self.pages.push_front(page);
            return Ok(answer);
        }
        let summary = sessions(&events)
            .into_iter()
            .find(|s| s.agent == agent)
            .ok_or_else(|| {
                ApiError::not_found(
                    "unknown_agent",
                    format!("no session of agent {agent} in execution {id}"),
                )
            })?;
        let (entries, older, bytes) = if let Some(path) = path {
            self.journal
                .page(path, agent, |entries| window::start(entries, limit))?
        } else {
            // The complete source is at most 64 KiB on this path.
            let entries = transcript(&events, agent);
            let bytes = entries.capacity()
                * size_of::<honeypot_core::projection::TranscriptEntry>()
                + 2 * 65536;
            (entries, false, bytes)
        };
        let saved = Arc::new(SavedTranscript {
            revision: uuid::Uuid::new_v4(),
            harness: summary.harness,
            recorded: Recorded::of(&events, agent),
            entries,
        });
        self.pages.retain(|p| p.agent != agent);
        if bytes <= BUDGET / 2 {
            self.pages.push_front(Page {
                agent: agent.into(),
                limit,
                source,
                revision: path.and_then(|_| self.journal.revision(agent)),
                saved: saved.clone(),
                older,
                bytes,
            });
            self.pages.truncate(8);
        }
        Ok((events, saved, older))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_core::{ExecutionEvent, HarnessKind};
    use honeypot_store::EventLog;

    #[test]
    fn concurrent_reads_share_the_page_and_another_agent_keeps_its_revision() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.jsonl");
        let (mut log, _) = EventLog::open(&path).unwrap();
        for agent in ["a", "b"] {
            log.append(ExecutionEvent::AgentSessionStarted {
                step: "build".into(),
                agent: agent.into(),
                name: agent.into(),
                harness: HarnessKind::Fake,
                model: None,
                account: None,
                handover: false,
            })
            .unwrap();
        }
        let cache = TranscriptCache::default();
        let id = ExecutionId::from("run");
        let page = |agent: &str| {
            cache
                .load(&id, agent, Some(&path), None, Some(1))
                .unwrap()
                .1
        };
        let first = std::thread::scope(|scope| {
            let other = scope.spawn(|| page("a"));
            let first = page("a");
            assert!(Arc::ptr_eq(&first, &other.join().unwrap()));
            first
        });
        let b = page("b");
        assert!(Arc::ptr_eq(&first, &page("a")));
        log.append(ExecutionEvent::AgentMessage {
            step: "build".into(),
            agent: "b".into(),
            text: "message".into(),
        })
        .unwrap();
        assert_eq!(first.revision, page("a").revision);
        assert_ne!(b.revision, page("b").revision);
        assert_eq!(b.entries[0].seq, 2);
        assert_eq!(page("b").entries[0].seq, 3);
        cache.forget(&id);
        assert_ne!(first.revision, page("a").revision);
    }

    #[test]
    fn byte_budget_evicts_the_oldest_run() {
        let cache = TranscriptCache::default();
        let first = cache.slot(&"a".into());
        cache.account(&first, BUDGET / 2);
        let second = cache.slot(&"b".into());
        cache.account(&second, BUDGET / 2 + 1);
        assert_eq!(Arc::strong_count(&first), 1);
        assert_eq!(Arc::strong_count(&second), 2);
        cache.account(&second, BUDGET + 1);
        assert!(lock(&cache.0).is_empty());
    }
}
