//! What the service tells the performance traces (`honeypot-trace`): its API, Git, the logbook and
//! the notes, which are the summary the human reads.

use std::time::{Duration, Instant};

use axum::body::HttpBody as _;
use axum::extract::{MatchedPath, Request, State};
use axum::middleware::Next;
use axum::response::Response;
use honeypot_core::{Actor, BatchClosed, BatchId, TaskEvent, TaskId};
use honeypot_git::Observing;
use honeypot_store::DataLayout;
use honeypot_trace::{Family, Limits, Line, NoteEnd, Tracer, What};
use jiff::Timestamp;

use crate::core::Core;

/// The service works the same without them: a folder that cannot be made only leaves them off.
///
/// Git is observed as long as the second value is kept.
pub(crate) fn open(layout: &DataLayout) -> (Tracer, Option<Observing>) {
    let dir = layout.traces_dir();
    let tracer = match Tracer::open(&dir, Limits::default()) {
        Ok(tracer) => tracer,
        Err(e) => {
            tracing::warn!(dir = %dir.display(), error = %e, "no performance traces");
            return (Tracer::off(), None);
        }
    };
    tracing::info!(dir = %dir.display(), "writing performance traces");
    tracer.write(|| {
        Line::now(What::Service {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            debug: cfg!(debug_assertions),
        })
    });
    let git = tracer.clone();
    let observing = honeypot_git::observe(move |name, took| git.call(Family::Git, name, took, 0));
    (tracer, Some(observing))
}

/// Each call of the API, by its route: never by its address, which holds ids.
pub(crate) async fn request(
    State(tracer): State<Tracer>,
    path: Option<MatchedPath>,
    request: Request,
    next: Next,
) -> Response {
    let route = path.map(|path| format!("{} {}", request.method(), path.as_str()));
    let began = Instant::now();
    let response = next.run(request).await;
    if let Some(route) = route {
        let bytes = response.body().size_hint().exact().unwrap_or(0);
        tracer.call(Family::Api, &route, began.elapsed(), bytes);
    }
    response
}

/// What keeps the summary page of a task up to date, beside the notes.
pub(crate) fn task_event(tracer: &Tracer, task: &TaskId, event: &TaskEvent) {
    let (run, what) = match event {
        TaskEvent::DocumentPublished {
            document,
            kind,
            version,
            summary,
            items,
            execution,
            ..
        } => (
            execution.as_ref().map(ToString::to_string),
            What::Document {
                name: document.clone(),
                kind: *kind,
                version: *version,
                summary_bytes: summary.len() as u64,
                items: count(items.len()),
            },
        ),
        TaskEvent::SummaryEdited(edition) => (
            None,
            What::Edition {
                revision: edition.revision,
                blocks: count(edition.blocks.len()),
            },
        ),
        TaskEvent::BatchNoted(noted) if noted.by == Actor::Human => (
            Some(noted.batch.execution().to_string()),
            What::Corrected {
                batch: noted.batch.to_string(),
            },
        ),
        _ => return,
    };
    tracer.write(|| {
        let mut line = Line::now(what).task(task.as_str());
        line.run = run;
        line
    });
}

/// The batch is in the journal. `took`: reading the journals and Git, for the first of those found
/// together.
pub(crate) fn batch(tracer: &Tracer, task: &TaskId, batch: &BatchClosed, took: Option<Duration>) {
    tracer.write(|| {
        let what = What::Batch {
            batch: batch.batch.to_string(),
            number: batch.number,
            work_ms: between(batch.started_at, batch.ended_at),
            late_ms: between(batch.ended_at, Timestamp::now()),
            agents: count(batch.facts.agents.len()),
            documents: count(batch.facts.documents.len()),
        };
        let line = Line::now(what);
        let line = match took {
            Some(took) => line.took(took),
            None => line,
        };
        line.task(task.as_str())
            .run(batch.batch.execution().to_string())
    });
}

/// The work on one note, from the moment it is asked for.
pub(crate) struct NoteTrace {
    tracer: Tracer,
    task: TaskId,
    batch: BatchId,
    asked: bool,
    /// When the work it tells was over.
    worked_until: Option<Timestamp>,
    began: Instant,
    pub source_bytes: Option<u64>,
    pub refused_lines: u32,
}

impl NoteTrace {
    /// `asked`: by the human.
    pub fn start(core: &Core, task: &TaskId, batch: &BatchId, asked: bool) -> Self {
        let tracer = core.tracer.clone();
        let ended = |runtime: std::sync::Arc<crate::core::TaskRuntime>| {
            runtime.read(|state| state.batch(batch).map(|entry| entry.ended_at))
        };
        let runtime = tracer.is_on().then(|| core.task(task).ok()).flatten();
        Self {
            tracer,
            task: task.clone(),
            batch: batch.clone(),
            asked,
            worked_until: runtime.and_then(ended),
            began: Instant::now(),
            source_bytes: None,
            refused_lines: 0,
        }
    }

    pub fn ends(self, end: NoteEnd) {
        self.tracer.write(|| {
            let what = What::Note {
                batch: self.batch.to_string(),
                asked: self.asked,
                late_ms: self.worked_until.map(|at| between(at, Timestamp::now())),
                source_bytes: self.source_bytes,
                refused_lines: self.refused_lines,
                end,
            };
            Line::now(what)
                .took(self.began.elapsed())
                .task(self.task.as_str())
                .run(self.batch.execution().to_string())
        });
    }
}

fn between(from: Timestamp, to: Timestamp) -> u64 {
    u64::try_from(to.duration_since(from).as_millis()).unwrap_or(0)
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}
